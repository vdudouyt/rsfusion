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
//! handler: the first complete set of rectangles after a splitter is created
//! (or re-oriented) is translated into divider positions, and afterwards the
//! split view alone decides how the panes divide the space. A user's drag
//! therefore survives the next layout pass and window resize, which is the
//! same deal the Qt5 port gets from `QSplitter`.
//!
//! Consequences worth knowing:
//!
//! * A pane added after the first layout re-derives all divider positions
//!   from the last rectangles and therefore discards any manual drag.
//! * The divider's thickness is not modelled by the layout's spacing. The
//!   positions come from the pane edges, so a few pixels of the layout gap
//!   are absorbed by the native divider.
//! * Hiding a pane with `Visible` hides its view but leaves its space in the
//!   split view; `NSSplitView` has no "remove from layout but keep the view"
//!   state that is not a collapse.
//! * A nested splitter is a pane of its outer splitter. It is given its frame
//!   by the outer split view; its own first split is derived from layout
//!   rectangles if it already has a non-zero frame by then. If the outer
//!   splitter sizes it only after its own layout pass, it shows the equal
//!   split `adjustSubviews` produces until the next layout pass.

use std::cell::RefCell;
use std::collections::HashMap;

use super::super::{support, AppKitBackend};
use crate::tree::EltId;
use crate::types::{PropKind, PropValue, Rect};
use objc2::rc::Retained;
use objc2_app_kit::{NSSplitView, NSSplitViewDividerStyle, NSView};
use objc2_foundation::{NSPoint, NSRect, NSSize};

/// The panes and last layout rectangles of one splitter. Kept here rather than
/// in the backend because it is entirely a splitter concern, like the scroll
/// bar's range table.
#[derive(Default)]
struct SplitterState {
    /// Pane element ids in creation/layout order, which is also the
    /// `NSSplitView` subview order and therefore the divider-index order.
    panes: Vec<EltId>,
    /// The last window-absolute rectangle each pane was given by the layout.
    rects: HashMap<EltId, Rect>,
    /// Whether the layout rectangles have already been turned into divider
    /// positions. While false, further pane geometry is collected; once true,
    /// pane geometry is ignored so a dragged divider stays where it is.
    positioned: bool,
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
/// hierarchy default), so it is detached first. `insertArrangedSubview` puts
/// it at the end of the split view's pane list, which matches the order in
/// which the layout emits the children.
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

    let index = SUPPORT.with(|support| {
        let mut support = support.borrow_mut();
        let state = support
            .splitters
            .get_mut(&splitter)
            .expect("a splitter view has a splitter state");
        let index = state.panes.len();
        state.panes.push(child);
        state.rects.remove(&child);
        // A new pane invalidates the split derived from the old pane count.
        state.positioned = false;
        support.pane_parent.insert(child, splitter);
        index
    });

    child_view.removeFromSuperview();
    split_view.insertArrangedSubview_atIndex(&child_view, index as isize);
    // Give the panes a sane equal division before the layout rectangles turn
    // into explicit divider positions, and keep the split view consistent
    // when a pane is added at runtime.
    split_view.adjustSubviews();
}

/// Drop the splitter bookkeeping for a destroyed node.
///
/// Removing the native view from its superview is `destroy_widget`'s job; this
/// only keeps the side tables from holding element ids of dead nodes. A
/// removed pane also invalidates the derived positions for the remaining
/// panes, so the next layout pass rebuilds them.
pub(super) fn forget(id: EltId) {
    SUPPORT.with(|support| {
        let mut support = support.borrow_mut();
        if let Some(parent) = support.pane_parent.remove(&id) {
            if let Some(state) = support.splitters.get_mut(&parent) {
                state.panes.retain(|&pane| pane != id);
                state.rects.remove(&id);
                state.positioned = false;
            }
        }
        if let Some(state) = support.splitters.remove(&id) {
            for pane in state.panes {
                support.pane_parent.remove(&pane);
            }
        }
    });
}

/// Re-flip split view frames after the content height changed.
///
/// The layout rectangles are window-absolute, but `ns_rect` turns them into
/// bottom-up AppKit frames using the content view's height. A window that grew
/// to satisfy its minimum size between two layout passes keeps the same
/// rectangle for a fixed-height splitter near the top, so no new `Geometry`
/// arrives for it and its frame would still be flipped against the old height.
/// Every other widget has the same stale-frame problem; for a splitter it is
/// worth correcting because the panes would otherwise sit underneath the
/// siblings that were re-flipped, which makes the splitter untouchable.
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

    if stale.is_empty() {
        return;
    }
    for (_, view, rect) in &stale {
        if let Some(split_view) = view.downcast_ref::<NSSplitView>() {
            split_view.setFrame(support::ns_rect(*rect, content_height));
            split_view.adjustSubviews();
        }
    }
    SUPPORT.with(|support| {
        let mut support = support.borrow_mut();
        for (id, _, _) in stale {
            if let Some(state) = support.splitters.get_mut(&id) {
                state.frame_height = content_height;
            }
        }
    });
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

    let content_height = backend.content_height();
    let positions = SUPPORT.with(|support| {
        let mut support = support.borrow_mut();
        let Some(state) = support.splitters.get_mut(&splitter) else {
            return None;
        };
        state.rects.insert(id, rect);
        if state.positioned {
            return None;
        }
        positions_from_rects(state, split_view, content_height)
    });
    if let Some(positions) = positions {
        set_positions(split_view, &positions);
    }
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
            // The divider positions were measured along the other axis.
            let content_height = backend.content_height();
            let positions = SUPPORT.with(|support| {
                let mut support = support.borrow_mut();
                let Some(state) = support.splitters.get_mut(&id) else {
                    return None;
                };
                state.positioned = false;
                positions_from_rects(state, split_view, content_height)
            });
            if let Some(positions) = positions {
                set_positions(split_view, &positions);
            }
            true
        }
        // The shared handler could set this frame, but doing it here lets the
        // split view refill its panes immediately instead of waiting for the
        // next pane geometry (which is consumed and never touches a frame).
        (PropKind::Geometry, PropValue::Rect(rect)) => {
            let content_height = backend.content_height();
            let frame = support::ns_rect(*rect, content_height);
            split_view.setFrame(frame);
            split_view.adjustSubviews();
            SUPPORT.with(|support| {
                if let Some(state) = support.borrow_mut().splitters.get_mut(&id) {
                    state.layout_rect = Some(*rect);
                    state.frame_height = content_height;
                }
            });
            true
        }
        // Visibility, tooltip and the rest stay with the shared handler.
        _ => false,
    }
}

/// Turn the recorded pane rectangles into divider positions, once every pane
/// has one. The positions are in the split view's own coordinate system:
/// `x` for vertical dividers, and a bottom-up `y` for horizontal ones.
fn positions_from_rects(
    state: &mut SplitterState,
    split_view: &NSSplitView,
    content_height: f64,
) -> Option<Vec<(isize, f64)>> {
    if state.panes.len() < 2 {
        return None;
    }
    let frame = split_view.frame();
    if frame.size.width <= 0.0 || frame.size.height <= 0.0 {
        return None;
    }
    if !state
        .panes
        .iter()
        .all(|pane| state.rects.contains_key(pane))
    {
        return None;
    }

    let vertical = split_view.isVertical();
    let positions: Vec<(isize, f64)> = state
        .panes
        .iter()
        .take(state.panes.len() - 1)
        .enumerate()
        .map(|(index, pane)| {
            let rect = state.rects[pane];
            let position = if vertical {
                // Divider between this pane and the next: this pane's right
                // edge, relative to the split view's left edge.
                (rect.x + rect.width) as f64 - frame.origin.x
            } else {
                // AppKit y grows upward. This pane's bottom edge in content
                // coordinates, relative to the split view's bottom edge.
                content_height - (rect.y + rect.height) as f64 - frame.origin.y
            };
            (index as isize, position)
        })
        .collect();

    state.positioned = true;
    Some(positions)
}

fn set_positions(split_view: &NSSplitView, positions: &[(isize, f64)]) {
    for &(index, position) in positions {
        let min = split_view.minPossiblePositionOfDividerAtIndex(index);
        let max = split_view.maxPossiblePositionOfDividerAtIndex(index);
        // A pair of panes that cannot fit at all reports min > max; leave the
        // split view's own adjustment in charge rather than passing a
        // nonsensical position.
        let position = if min <= max {
            position.clamp(min, max)
        } else {
            position
        };
        split_view.setPosition_ofDividerAtIndex(position, index);
    }
}
