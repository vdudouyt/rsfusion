//! `<Splitter>` — a native `NSSplitView`.
//!
//! This is the one widget that cannot stay inside the port's flat native
//! hierarchy. A split view *owns* its panes: they are its subviews, and it
//! sizes them itself as the divider moves or the split view resizes. The
//! logical children of a `<Splitter>` are therefore moved out of the content
//! view and into the `NSSplitView` by [`adopt`], which the backend calls for
//! every child whose logical parent is a splitter.
//!
//! That reparenting creates the one place where the layout pass and AppKit
//! disagree. The layout gives every node a window-absolute rectangle, but a
//! pane's frame is in the split view's coordinates and belongs to
//! `NSSplitView`. Writing those absolute rectangles into the panes would make
//! them overlap and undo the split. So pane geometry is *consumed* by the
//! backend (see [`layout_pane`]) instead of reaching the shared `Geometry`
//! handler.
//!
//! What is kept instead is a *share* per pane: a relative weight, not a
//! position. Divider positions are computed from those shares against the
//! split view's current length whenever the split needs to be laid out again.
//! That single representation is what gives the splitter the behaviour its Qt
//! counterpart gets from `QSplitter`:
//!
//! * A user drag is read back from the native divider positions and turns into
//!   new shares, so it survives every later layout pass. Once dragged, nothing
//!   redistributes panes except a resize, a pane joining or leaving the split,
//!   or a pane being hidden.
//! * Until the user drags a divider, fresh layout rectangles are the authority
//!   on pane sizes, so a window clamped to the screen on first show or resized
//!   keeps fixed-width tracks at their declared width. After a drag, the shares
//!   are scaled against the splitter's new length so the user's split survives
//!   a resize instead of the last pane swallowing the difference.
//! * A pane added after the first layout gets its own share; the existing
//!   panes keep theirs.
//! * A pane hidden with `Visible` is taken out of the arranged panes and its
//!   share is remembered, so the rest fills its space and showing it again
//!   gives it the same share back.
//!
//! Panes never collapse: an [`NSSplitViewDelegate`] declines
//! `splitView:canCollapseSubview:` and keeps each divider at least a few points
//! away from either end of its neighbouring panes, mirroring Qt's
//! `childrenCollapsible(false)`.
//!
//! A nested splitter is a pane of its outer splitter and only receives its
//! final frame after the outer one has laid out. Its own first split is derived
//! from stored pane rectangles once that frame is usable, which
//! [`refresh_frames`] does on the next layout step; later frame changes rescale
//! its shares in place.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use super::super::{support, AppKitBackend};
use crate::tree::EltId;
use crate::types::{PropKind, PropValue, Rect};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSSplitView, NSSplitViewDelegate, NSSplitViewDividerStyle, NSView};
use objc2_foundation::{NSInteger, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize};

/// The smallest slice of a split a divider may leave for a pane, in points.
/// Qt's `childrenCollapsible(false)` keeps the equivalent floor.
const MIN_PANE: f64 = 8.0;

/// Compare two divider positions: AppKit rounds frames to whole points, so a
/// difference below half a point is not a drag.
const POSITION_EPSILON: f64 = 0.5;

define_class!(
    /// Keeps panes from collapsing and from being dragged below [`MIN_PANE`].
    ///
    /// The protocol is main-thread-only, so the class is too. It carries no
    /// state: the constraint can be read off the split view's own subviews.
    // SAFETY: `NSObject` has no subclassing requirements, the class has no
    // `Drop`, and AppKit only calls it on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    struct SplitViewDelegate;

    impl SplitViewDelegate {}

    unsafe impl NSObjectProtocol for SplitViewDelegate {}

    unsafe impl NSSplitViewDelegate for SplitViewDelegate {
        #[unsafe(method(splitView:canCollapseSubview:))]
        fn can_collapse(&self, _split_view: &NSSplitView, _subview: &NSView) -> bool {
            // Mirrors QSplitter's `childrenCollapsible(false)`.
            false
        }

        #[unsafe(method(splitView:constrainMinCoordinate:ofSubviewAt:))]
        fn constrain_min(
            &self,
            split_view: &NSSplitView,
            proposed: f64,
            divider_index: NSInteger,
        ) -> f64 {
            let subviews = split_view.arrangedSubviews();
            let Ok(index) = usize::try_from(divider_index) else {
                return proposed;
            };
            if index >= subviews.count() {
                return proposed;
            }
            let subview = subviews.objectAtIndex(index);
            if subview.isHidden() {
                return proposed;
            }
            let frame = subview.frame();
            let start = if split_view.isVertical() {
                frame.origin.x
            } else {
                frame.origin.y
            };
            proposed.max(start + MIN_PANE)
        }

        #[unsafe(method(splitView:constrainMaxCoordinate:ofSubviewAt:))]
        fn constrain_max(
            &self,
            split_view: &NSSplitView,
            proposed: f64,
            divider_index: NSInteger,
        ) -> f64 {
            let Ok(index) = usize::try_from(divider_index) else {
                return proposed;
            };
            let Some(index) = index.checked_add(1) else {
                return proposed;
            };
            let subviews = split_view.arrangedSubviews();
            if index >= subviews.count() {
                return proposed;
            }
            let subview = subviews.objectAtIndex(index);
            if subview.isHidden() {
                return proposed;
            }
            let frame = subview.frame();
            let end = if split_view.isVertical() {
                frame.origin.x + frame.size.width
            } else {
                frame.origin.y + frame.size.height
            };
            proposed.min(end - MIN_PANE)
        }
    }
);

impl SplitViewDelegate {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>();
        unsafe { msg_send![this, init] }
    }
}

/// The panes, their shares and last layout rectangles of one splitter. Kept
/// here rather than in the backend because it is entirely a splitter concern,
/// like the scroll bar's range table.
#[derive(Default)]
struct SplitterState {
    /// Pane element ids in creation/layout order, which is also the
    /// `NSSplitView` arranged-subview order and therefore the divider-index
    /// order.
    panes: Vec<EltId>,
    /// The last window-absolute rectangle each pane was given by the layout.
    /// Used to derive the first split, and otherwise only to notice that a
    /// pane has been laid out at all.
    rects: HashMap<EltId, Rect>,
    /// Whether the layout rectangles have already been turned into shares.
    /// While false, further pane geometry is collected. Once true, layout
    /// rectangles refresh the shares until the user drags a divider; after
    /// that, only a pane change or resize redistributes the split.
    positioned: bool,
    /// Set once the user moves a divider. Until then the layout rectangles are
    /// the authority on pane sizes, so a window resized by the system (or one
    /// clamped to the screen on first show) keeps fixed tracks at their
    /// declared widths instead of scaling them proportionally. After a drag,
    /// shares scale on resize so the user's split survives.
    dragged: bool,
    /// Relative share of each pane. Shares are kept for hidden panes too, so
    /// showing a pane again restores the space it had. This, not a position,
    /// is what a drag updates and what a resize scales.
    weights: HashMap<EltId, f64>,
    /// Panes taken out of the split by `Visible = false`.
    hidden: HashSet<EltId>,
    /// The divider positions last written, in the split view's own coordinate
    /// system and in arranged-subview order. A difference between these and
    /// the native positions means the user dragged a divider.
    applied: Vec<f64>,
    /// The split view's axis length `applied` was computed for. A different
    /// length means the splitter was resized, not that a divider was dragged.
    axis: f64,
    /// The last layout rectangle of the split view itself. It is kept because
    /// `ns_rect` flips `y` against the *current* content height, and the
    /// window can grow between two layout passes without changing this
    /// rectangle (a fixed-height splitter at the top, for one). The runner
    /// only re-sends a geometry prop when the rectangle changes, so without
    /// this the split view would keep a frame flipped against the old height
    /// and slide under its later siblings.
    layout_rect: Option<Rect>,
    /// The content height `layout_rect` was last flipped against.
    frame_height: f64,
}

#[derive(Default)]
struct SplitSupport {
    splitters: HashMap<EltId, SplitterState>,
    /// Reverse lookup: a pane back to the splitter that owns it. This is what
    /// tells the backend that a child's `Geometry` is not its own to apply.
    pane_parent: HashMap<EltId, EltId>,
}

thread_local! {
    static SUPPORT: RefCell<SplitSupport> = RefCell::new(SplitSupport::default());
}

pub(super) fn create(backend: &mut AppKitBackend, id: EltId, parent: &NSView) -> Retained<NSView> {
    let split = NSSplitView::initWithFrame(
        backend.mtm().alloc(),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0)),
    );
    // Like `QSplitter`, the default is a vertical stack; the `Orientation`
    // prop switches it to side-by-side panes for `horizontal="true"`.
    split.setVertical(false);
    split.setDividerStyle(NSSplitViewDividerStyle::Thin);
    // Panes are added and removed from the arranged list by hand: hiding a
    // pane must take it out of the split without taking the view itself out of
    // the split view.
    split.setArrangesAllSubviews(false);

    let delegate = SplitViewDelegate::new(backend.mtm());
    split.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    // `delegate` is a weak property, so the backend has to keep it alive.
    backend.retain_target(id, delegate);

    parent.addSubview(&split);

    SUPPORT.with(|support| {
        support
            .borrow_mut()
            .splitters
            .insert(id, SplitterState::default());
    });

    Retained::into_super(split)
}

/// Move a freshly created logical child of `splitter` into the split view.
///
/// The backend has already parented it to the window's content view (the flat
/// hierarchy default), so it is detached first. `insertArrangedSubview` puts it
/// at the end of the split view's pane list, which matches the order in which
/// the layout emits the children. A pane that arrives after the first split has
/// been derived gets its own share without disturbing the existing ones.
pub(super) fn adopt(backend: &mut AppKitBackend, splitter: EltId, child: EltId) {
    if SUPPORT.with(|support| support.borrow().pane_parent.contains_key(&child)) {
        return;
    }

    let Some(splitter_view) = backend.widgets.get(&splitter).cloned() else {
        return;
    };
    let Some(child_view) = backend.widgets.get(&child).cloned() else {
        return;
    };
    let Some(split_view) = splitter_view.downcast_ref::<NSSplitView>() else {
        return;
    };

    let (index, positioned) = SUPPORT.with(|support| {
        let mut support = support.borrow_mut();
        let state = support
            .splitters
            .get_mut(&splitter)
            .expect("a splitter view has a splitter state");
        let weight = mean_weight(state).unwrap_or(1.0);
        let index = state.panes.len();
        state.panes.push(child);
        state.rects.remove(&child);
        state.hidden.remove(&child);
        state.weights.insert(child, weight);
        let arranged = arranged_index(state, index);
        let positioned = state.positioned;
        support.pane_parent.insert(child, splitter);
        (arranged, positioned)
    });

    child_view.removeFromSuperview();
    split_view.insertArrangedSubview_atIndex(&child_view, index as isize);
    if positioned {
        // Keep the current shares and give the newcomer its share out of the
        // remaining space.
        reapply(backend, splitter, split_view, false);
    }
    // Before the first split is derived the panes stay at zero size; the
    // layout rectangles turn into shares on the first complete set, which
    // arrives in the same update pass.
}

/// Drop the splitter bookkeeping for a destroyed node.
///
/// Removing the native view from its superview is `destroy_widget`'s job; this
/// only keeps the side tables from holding element ids of dead nodes and, for a
/// pane, lets the remaining panes fill the gap right away.
pub(super) fn forget(backend: &AppKitBackend, id: EltId) {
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
            if let Some(split_view) = view.downcast_ref::<NSSplitView>() {
                if let Some(pane_view) = backend.widgets.get(&id) {
                    // The view itself is removed from its superview right
                    // after this call; take it out of the split first so the
                    // remaining panes fill the space.
                    split_view.removeArrangedSubview(pane_view);
                }
                reapply(backend, splitter, split_view, false);
            }
        }
    }
}

/// Hide or show `pane` and let the rest of the split take or give back its
/// space. A pane hidden this way is removed from the arranged panes rather than
/// merely hidden, so `NSSplitView` stops dividing space for it. Its share stays
/// in the side table and comes back with it.
///
/// Returns true when `id` is a pane; the shared `Visible` handler still runs so
/// the native view is hidden/shown as usual.
pub(super) fn set_pane_visible(backend: &AppKitBackend, pane: EltId, visible: bool) -> bool {
    let Some(splitter) = SUPPORT.with(|support| support.borrow().pane_parent.get(&pane).copied())
    else {
        return false;
    };
    let Some(splitter_view) = backend.widgets.get(&splitter) else {
        return false;
    };
    let Some(split_view) = splitter_view.downcast_ref::<NSSplitView>() else {
        return false;
    };
    let Some(pane_view) = backend.widgets.get(&pane) else {
        return false;
    };

    let index = SUPPORT.with(|support| {
        let mut support = support.borrow_mut();
        let Some(state) = support.splitters.get_mut(&splitter) else {
            return None;
        };
        let index = state.panes.iter().position(|&other| other == pane)?;
        if visible {
            state.hidden.remove(&pane);
            if !state.weights.contains_key(&pane) {
                let weight = mean_weight(state).unwrap_or(1.0);
                state.weights.insert(pane, weight);
            }
            Some(arranged_index(state, index))
        } else {
            state.hidden.insert(pane);
            Some(index)
        }
    });
    let Some(index) = index else {
        return true;
    };

    if visible {
        split_view.insertArrangedSubview_atIndex(pane_view, index as isize);
        pane_view.setHidden(false);
    } else {
        split_view.removeArrangedSubview(pane_view);
        pane_view.setHidden(true);
    }
    // `reapply` writes every remaining pane's frame from the leading edge, so
    // a pane removed at the leading edge does not leave the rest starting
    // where it used to.
    reapply(backend, splitter, split_view, false);
    true
}

/// Re-flip split view frames after the content height changed, and give a
/// nested splitter its first split once the outer one has handed it its frame.
///
/// The layout rectangles are window-absolute, but `ns_rect` turns them into
/// bottom-up AppKit frames using the content view's height. A window that grew
/// to satisfy its minimum size between two layout passes keeps the same
/// rectangle for a fixed-height splitter near the top, so no new `Geometry`
/// arrives for it and its frame would still be flipped against the old height.
/// Every other widget has the same stale-frame problem; for a splitter it is
/// worth correcting because the panes would otherwise sit underneath the
/// siblings that were re-flipped, which makes the splitter untouchable.
///
/// The same pass is the first moment a nested splitter can be laid out: it is a
/// pane, so its frame comes from the outer split view rather than from its own
/// `Geometry` prop. When its pane rectangles were already known while its frame
/// was still empty, the split is derived here.
pub(super) fn refresh_frames(backend: &AppKitBackend) {
    let content_height = backend.content_height();
    let stale: Vec<(EltId, Retained<NSView>, Rect)> = SUPPORT.with(|support| {
        let support = support.borrow();
        support
            .splitters
            .iter()
            .filter_map(|(&id, state)| {
                // A nested splitter's frame belongs to its outer split view.
                if support.pane_parent.contains_key(&id) {
                    return None;
                }
                let rect = state.layout_rect?;
                if (state.frame_height - content_height).abs() < 0.5 {
                    return None;
                }
                Some((id, backend.widgets.get(&id)?.clone(), rect))
            })
            .collect()
    });

    for (id, view, rect) in &stale {
        if let Some(split_view) = view.downcast_ref::<NSSplitView>() {
            split_view.setFrame(support::ns_rect(*rect, content_height));
            // The height changed under a splitter whose own length did not;
            // capture a drag that has not been seen by a layout yet.
            reapply(backend, *id, split_view, true);
        }
    }
    if !stale.is_empty() {
        SUPPORT.with(|support| {
            let mut support = support.borrow_mut();
            for (id, _, _) in stale {
                if let Some(state) = support.splitters.get_mut(&id) {
                    state.frame_height = content_height;
                }
            }
        });
    }

    let pending: Vec<(EltId, Retained<NSView>)> = SUPPORT.with(|support| {
        let support = support.borrow();
        support
            .splitters
            .iter()
            .filter_map(|(&id, state)| {
                if !support.pane_parent.contains_key(&id) {
                    return None;
                }
                let view = backend.widgets.get(&id)?.clone();
                let split_view = view.downcast_ref::<NSSplitView>()?;
                let axis = axis_length(split_view);
                if axis <= 0.0 {
                    return None;
                }
                // Already positioned at this length: a drag must not be
                // overwritten by a refresh triggered by an unrelated prop.
                if state.positioned && (state.axis - axis).abs() < POSITION_EPSILON {
                    return None;
                }
                Some((id, view))
            })
            .collect()
    });

    for (id, view) in pending {
        if let Some(split_view) = view.downcast_ref::<NSSplitView>() {
            reapply(backend, id, split_view, false);
        }
    }
}

/// Consume the `Geometry` of a split view's pane.
///
/// Returns true when `id` is a pane, whether or not the rectangles are
/// complete enough to place the dividers yet: in either case the pane's frame
/// must not be written with a window-absolute rectangle.
pub(super) fn layout_pane(backend: &AppKitBackend, id: EltId, rect: Rect) -> bool {
    let Some(splitter) = SUPPORT.with(|support| support.borrow().pane_parent.get(&id).copied())
    else {
        return false;
    };

    let Some(splitter_view) = backend.widgets.get(&splitter).cloned() else {
        // The splitter is gone but the child still is not; it is not adopted
        // by anything any more, so let the shared handler position it.
        return false;
    };
    let Some(split_view) = splitter_view.downcast_ref::<NSSplitView>() else {
        return false;
    };

    SUPPORT.with(|support| {
        let mut support = support.borrow_mut();
        if let Some(state) = support.splitters.get_mut(&splitter) {
            state.rects.insert(id, rect);
            if !state.dragged
                && state.positioned
                && layout_rects_match_axis(state, split_view)
            {
                derive_weights_from_rects(state, split_view);
            }
        }
    });
    reapply(backend, splitter, split_view, true);
    true
}

pub(super) fn apply(
    backend: &mut AppKitBackend,
    id: EltId,
    view: &NSView,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    let Some(split_view) = view.downcast_ref::<NSSplitView>() else {
        return false;
    };

    match (prop, value) {
        // `horizontal = true` means panes side by side, i.e. a split view with
        // vertical dividers.
        (PropKind::Orientation, PropValue::Bool(horizontal)) => {
            split_view.setVertical(*horizontal);
            // The shares were measured along the other axis; let the next
            // complete set of pane rectangles re-derive them.
            SUPPORT.with(|support| {
                if let Some(state) = support.borrow_mut().splitters.get_mut(&id) {
                    state.positioned = false;
                    state.dragged = false;
                    state.applied.clear();
                }
            });
            reapply(backend, id, split_view, false);
            true
        }
        // The shared handler could set this frame, but doing it here lets the
        // split view refill its panes immediately instead of waiting for the
        // next pane geometry (which is consumed and never touches a frame).
        (PropKind::Geometry, PropValue::Rect(rect)) => {
            // Pick up a drag against the old length before the resize can
            // shuffle the pane frames underneath it.
            reapply(backend, id, split_view, true);

            let content_height = backend.content_height();
            split_view.setFrame(support::ns_rect(*rect, content_height));
            SUPPORT.with(|support| {
                if let Some(state) = support.borrow_mut().splitters.get_mut(&id) {
                    state.layout_rect = Some(*rect);
                    state.frame_height = content_height;
                }
            });
            // The new length scales the stored shares; panes keep their
            // relative sizes instead of one of them taking the difference.
            reapply(backend, id, split_view, false);
            true
        }
        // Visibility, tooltip and the rest stay with the shared handler.
        _ => false,
    }
}

/// Recompute the pane widths of `splitter` from its shares and write the pane
/// frames, recording the divider positions that result.
///
/// `allow_capture` is true at points where the native positions can only have
/// moved because the user dragged a divider. When the splitter has just been
/// resized, the native positions moved with it and the stored shares are the
/// thing to keep, so capture is disabled.
fn reapply(backend: &AppKitBackend, id: EltId, split_view: &NSSplitView, allow_capture: bool) {
    let plan = SUPPORT.with(|support| {
        let mut support = support.borrow_mut();
        let state = support.splitters.get_mut(&id)?;
        let visible = visible_panes(state);
        if visible.is_empty() {
            return None;
        }
        if visible.len() == 1 {
            // No dividers to place; the lone pane fills the split view.
            state.applied.clear();
            return Some(Plan {
                panes: visible,
                widths: vec![axis_length(split_view)],
            });
        }
        let widths = plan_widths(backend, state, split_view, allow_capture)?;
        Some(Plan {
            panes: visible,
            widths,
        })
    });

    let Some(plan) = plan else {
        return;
    };
    apply_frames(backend, split_view, &plan.panes, &plan.widths);

    // Remember the resulting divider positions. A later pass compares the
    // native positions against these to tell a user drag from the split
    // view's own housekeeping.
    let (actual, axis) = SUPPORT.with(|support| {
        let mut support = support.borrow_mut();
        let Some(state) = support.splitters.get_mut(&id) else {
            return (Vec::new(), 0.0);
        };
        (
            read_positions(backend, state, split_view),
            axis_length(split_view),
        )
    });
    SUPPORT.with(|support| {
        if let Some(state) = support.borrow_mut().splitters.get_mut(&id) {
            state.applied = actual;
            state.axis = axis;
        }
    });
}

struct Plan {
    panes: Vec<EltId>,
    widths: Vec<f64>,
}

/// Write the pane frames directly instead of going through
/// `setPosition:ofDividerAtIndex:`.
///
/// AppKit's divider positions are derived from the current pane frames, and
/// right after the split view has grown from zero size those frames are
/// degenerate enough that the reported maximum equals the minimum, so a
/// position would be clamped to nothing. The frames are the ground truth the
/// user drags anyway; writing them in pane order gives the same result and is
/// well-defined even on the very first layout.
fn apply_frames(
    backend: &AppKitBackend,
    split_view: &NSSplitView,
    panes: &[EltId],
    widths: &[f64],
) {
    let vertical = split_view.isVertical();
    let bounds = split_view.bounds();
    let thickness = split_view.dividerThickness();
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
            cursor += thickness;
        }
        if let Some(view) = backend.widgets.get(pane) {
            // A nested splitter is sized here, not by its own `Geometry` prop.
            // Capture a drag on it before its frame changes underneath it, and
            // rescale its panes against the new frame afterwards, so a window
            // resize or an outer drag does not leave it with stale shares.
            if let Some(nested) = view.downcast_ref::<NSSplitView>() {
                reapply(backend, *pane, nested, true);
            }
            let origin = if vertical {
                NSPoint::new(cursor, bounds.origin.y)
            } else {
                NSPoint::new(bounds.origin.x, cursor)
            };
            let size = if vertical {
                NSSize::new(*width, cross)
            } else {
                NSSize::new(cross, *width)
            };
            view.setFrame(NSRect::new(origin, size));
            if let Some(nested) = view.downcast_ref::<NSSplitView>() {
                reapply(backend, *pane, nested, false);
            }
        }
        cursor += width;
    }
}

/// Turn the pane shares into pane widths, once the first split has been
/// derived.
fn plan_widths(
    backend: &AppKitBackend,
    state: &mut SplitterState,
    split_view: &NSSplitView,
    allow_capture: bool,
) -> Option<Vec<f64>> {
    let axis = axis_length(split_view);
    if axis <= 0.0 {
        return None;
    }
    let visible = visible_panes(state);
    if visible.len() < 2 {
        return None;
    }

    if !state.positioned {
        // The first complete set of rectangles becomes the shares. A splitter
        // that is itself a pane may only get a usable frame after this point;
        // `refresh_frames` retries then.
        if !visible.iter().all(|pane| state.rects.contains_key(pane)) {
            return None;
        }
        derive_weights_from_rects(state, split_view);
        state.positioned = true;
        state.applied.clear();
    } else if allow_capture && (axis - state.axis).abs() < POSITION_EPSILON {
        // Same length as when the positions were written: a difference can
        // only come from the user moving a divider.
        let current = read_positions(backend, state, split_view);
        if !positions_equal(&current, &state.applied) {
            capture_weights(backend, state, split_view);
        }
    }

    let thickness = split_view.dividerThickness();
    let available = (axis - thickness * (visible.len() - 1) as f64).max(0.0);
    let total: f64 = visible.iter().map(|pane| weight_of(state, *pane)).sum();
    Some(
        visible
            .iter()
            .map(|pane| weight_of(state, *pane) / total * available)
            .collect(),
    )
}

/// Take the native pane extents as the new shares. Called when a drag has
/// moved the dividers since they were last written.
fn capture_weights(backend: &AppKitBackend, state: &mut SplitterState, split_view: &NSSplitView) {
    state.dragged = true;
    let vertical = split_view.isVertical();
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
}

/// Whether the stored pane rectangles describe a complete layout for the
/// split view's current length. Pane rectangles arrive one widget at a time,
/// so during a resize the first update would otherwise mix new and old sizes.
fn layout_rects_match_axis(state: &SplitterState, split_view: &NSSplitView) -> bool {
    let visible = visible_panes(state);
    if visible.len() < 2 {
        return false;
    }
    let vertical = split_view.isVertical();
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
    ((end - start) - axis_length(split_view)).abs() <= 1.0
}

/// Derive shares from the pane rectangles the layout handed out.
fn derive_weights_from_rects(state: &mut SplitterState, split_view: &NSSplitView) {
    let vertical = split_view.isVertical();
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

/// The panes currently taking part in the split, in pane order.
fn visible_panes(state: &SplitterState) -> Vec<EltId> {
    state
        .panes
        .iter()
        .copied()
        .filter(|pane| !state.hidden.contains(pane))
        .collect()
}

/// The index a pane gets (or has) in `NSSplitView.arrangedSubviews`, which is
/// the number of visible panes before it.
fn arranged_index(state: &SplitterState, pane_index: usize) -> usize {
    state.panes[..pane_index]
        .iter()
        .filter(|pane| !state.hidden.contains(*pane))
        .count()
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

fn axis_length(split_view: &NSSplitView) -> f64 {
    let size = split_view.frame().size;
    if split_view.isVertical() {
        size.width
    } else {
        size.height
    }
}

/// The divider positions currently in the native split view.
fn read_positions(
    backend: &AppKitBackend,
    state: &SplitterState,
    split_view: &NSSplitView,
) -> Vec<f64> {
    let vertical = split_view.isVertical();
    let mut visible = visible_panes(state);
    // The last pane has no divider after it.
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
