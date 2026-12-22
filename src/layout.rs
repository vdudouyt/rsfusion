use crate::ports::Services;
use crate::tree::{EltId, WidgetTree};
use crate::types::{Policy, QueryKind, Rect};
use std::collections::HashMap;

/// Lay `root` out in an `avail_w` x `avail_h` area, inset by `margin` (the
/// window's declared margin; inner containers add none of their own).
pub fn compute_layout(
    tree: &WidgetTree,
    root: EltId,
    avail_w: i32,
    avail_h: i32,
    margin: i32,
    backend: &dyn Services,
) -> Vec<(EltId, Rect)> {
    let _queue_guard = crate::core::event::enter_event_queue(tree.event_queue());
    let mut rects = Vec::new();
    let mut cache = LayoutCache::default();
    layout_node(
        tree, root, 0, 0, avail_w, avail_h, margin, backend, &mut cache, &mut rects,
    );
    rects
}

/// The size `id` needs to show its content without clipping: children measured
/// recursively, laid out on the same grid `layout_node` uses, plus spacing and
/// `margin`. Windows size themselves to at least this, so one declared smaller
/// than its widgets still renders in full.
pub fn natural_size(
    tree: &WidgetTree,
    id: EltId,
    margin: i32,
    backend: &dyn Services,
) -> (i32, i32) {
    let _queue_guard = crate::core::event::enter_event_queue(tree.event_queue());
    let mut cache = LayoutCache::default();
    natural_size_cached(tree, id, margin, &mut cache, backend)
}

/// The smallest size `id` can be squeezed to without violating fixed/minimum
/// constraints. Expanding widgets may shrink below their preferred size down to
/// this floor; non-expanding widgets keep their natural size. Used for native
/// window minimum sizes (a declared `minwidth`/`minheight` is a floor, not a
/// preferred size).
pub fn minimum_size(
    tree: &WidgetTree,
    id: EltId,
    margin: i32,
    backend: &dyn Services,
) -> (i32, i32) {
    let _queue_guard = crate::core::event::enter_event_queue(tree.event_queue());
    let mut cache = LayoutCache::default();
    minimum_size_cached(tree, id, margin, &mut cache, backend)
}

/// Per-pass memoisation for natural/minimum sizes. Layout asks for the same
/// child hints at several levels; without this, computing shrink floors for a
/// nested overflow would re-walk the whole subtree repeatedly.
#[derive(Default)]
struct LayoutCache {
    leaves: HashMap<EltId, (i32, i32)>,
    natural: HashMap<(EltId, i32), (i32, i32)>,
    minimum: HashMap<(EltId, i32), (i32, i32)>,
}

/// The floor declared on a node itself. Like `measure`, a fixed size wins over
/// a minimum-size floor when both name the same axis.
fn node_floor(node: &crate::tree::Node, horizontal: bool) -> i32 {
    let fixed = if horizontal {
        node.fixed_width
    } else {
        node.fixed_height
    };
    let minimum = if horizontal {
        node.min_width
    } else {
        node.min_height
    };
    fixed.or(minimum).unwrap_or(0).max(0)
}

fn leaf_size_cached(
    tree: &WidgetTree,
    id: EltId,
    cache: &mut LayoutCache,
    backend: &dyn Services,
) -> (i32, i32) {
    if let Some(&size) = cache.leaves.get(&id) {
        return size;
    }
    let node = tree.node(id);
    // A self-drawn widget's preferred size belongs to the widget (`SelfDrawn::size`),
    // not to its most recent allocated Canvas. Asking the port for it would measure
    // the previous frame's geometry and turn an expanding canvas into a one-way
    // ratchet that can grow but never shrink.
    let (w, h) = match node.self_drawn.as_ref() {
        Some(drawn) => {
            let (w, h) = drawn.size();
            (w.max(0), h.max(0))
        }
        None => backend.query(id, QueryKind::SizeHint),
    };
    let size = (
        node.fixed_width
            .unwrap_or_else(|| w.max(node.min_width.unwrap_or(0))),
        node.fixed_height
            .unwrap_or_else(|| h.max(node.min_height.unwrap_or(0))),
    );
    cache.leaves.insert(id, size);
    size
}

fn natural_size_cached(
    tree: &WidgetTree,
    id: EltId,
    margin: i32,
    cache: &mut LayoutCache,
    backend: &dyn Services,
) -> (i32, i32) {
    let key = (id, margin);
    if let Some(&size) = cache.natural.get(&key) {
        return size;
    }
    let node = tree.node(id);
    let children = visible_children(tree, id);
    let size = if children.is_empty() {
        leaf_size_cached(tree, id, cache, backend)
    } else {
        let cells = cell_placements(tree, id, &children);
        let (n_rows, n_cols) = grid_extent(&cells);
        let sizes: Vec<(i32, i32)> = children
            .iter()
            .map(|&c| measure_cached(tree, c, cache, backend))
            .collect();
        let mobile_shrink = backend.layout_shrinks_unexpanded_tracks();
        let (_, col_expanding) =
            expanding_tracks(tree, &children, &cells, n_rows, n_cols, mobile_shrink);
        let (col_natural, row_natural) =
            natural_tracks(&cells, &sizes, &col_expanding, n_rows, n_cols);
        let spacing = spacing_of(node);
        (
            col_natural.iter().sum::<i32>() + spacing * (n_cols as i32 - 1).max(0) + 2 * margin,
            row_natural.iter().sum::<i32>() + spacing * (n_rows as i32 - 1).max(0) + 2 * margin,
        )
    };
    cache.natural.insert(key, size);
    size
}

fn minimum_size_cached(
    tree: &WidgetTree,
    id: EltId,
    margin: i32,
    cache: &mut LayoutCache,
    backend: &dyn Services,
) -> (i32, i32) {
    let key = (id, margin);
    if let Some(&size) = cache.minimum.get(&key) {
        return size;
    }
    let node = tree.node(id);
    let floor_w = node_floor(node, true);
    let floor_h = node_floor(node, false);
    let mobile_shrink = backend.layout_shrinks_unexpanded_tracks();
    let children = visible_children(tree, id);
    let size = if children.is_empty() {
        if mobile_shrink {
            // Mobile backends expose the usable shrink floor of each widget
            // through MinSizeHint. A declared fixed size still wins; otherwise
            // the queried hint is a floor clamped to the natural size. This
            // also covers SelfDrawn: small icons floor at their own size while
            // large canvases can shrink toward the backend hint.
            let natural = leaf_size_cached(tree, id, cache, backend);
            let (hint_w, hint_h) = backend.query(id, QueryKind::MinSizeHint);
            let hint_w = hint_w.max(0).min(natural.0.max(0));
            let hint_h = hint_h.max(0).min(natural.1.max(0));
            let width = match node.fixed_width {
                Some(fixed) => fixed.max(0),
                None => node.min_width.unwrap_or(0).max(hint_w).max(0),
            };
            let height = match node.fixed_height {
                Some(fixed) => fixed.max(0),
                None => node.min_height.unwrap_or(0).max(hint_h).max(0),
            };
            (width, height)
        } else {
            (floor_w, floor_h)
        }
    } else {
        let cells = cell_placements(tree, id, &children);
        let (n_rows, n_cols) = grid_extent(&cells);
        let (_, col_expanding) =
            expanding_tracks(tree, &children, &cells, n_rows, n_cols, mobile_shrink);

        let mut child_min: Vec<(i32, i32)> = Vec::with_capacity(children.len());
        for &child in &children {
            let (mw, mh) = minimum_size_cached(tree, child, 0, cache, backend);
            let (nw, nh) = measure_cached(tree, child, cache, backend);
            child_min.push((
                if mobile_shrink || expands(tree, child, Axis::Hor, mobile_shrink) {
                    mw
                } else {
                    nw
                },
                if mobile_shrink || expands(tree, child, Axis::Vert, mobile_shrink) {
                    mh
                } else {
                    nh
                },
            ));
        }
        let (col_floors, row_floors) =
            natural_tracks(&cells, &child_min, &col_expanding, n_rows, n_cols);
        let spacing = spacing_of(node);
        let content_w =
            col_floors.iter().sum::<i32>() + spacing * (n_cols as i32 - 1).max(0) + 2 * margin;
        let content_h =
            row_floors.iter().sum::<i32>() + spacing * (n_rows as i32 - 1).max(0) + 2 * margin;
        // Fixed size overrides the content floor, exactly like `measure_cached`
        // (fixed wins over a minimum-size floor on the same axis).
        let width = match node.fixed_width {
            Some(fixed) => fixed.max(0),
            None => content_w.max(floor_w),
        };
        let height = match node.fixed_height {
            Some(fixed) => fixed.max(0),
            None => content_h.max(floor_h),
        };
        (width, height)
    };
    cache.minimum.insert(key, size);
    size
}

/// How much space a child wants. A widget that holds other widgets has no Qt
/// layout of its own, so Qt reports no useful hint for it — its size comes from
/// what is inside. Only leaves are measured natively.
fn measure_cached(
    tree: &WidgetTree,
    id: EltId,
    cache: &mut LayoutCache,
    backend: &dyn Services,
) -> (i32, i32) {
    if is_hidden(tree, id) {
        return (0, 0);
    }
    if visible_children(tree, id).is_empty() {
        leaf_size_cached(tree, id, cache, backend)
    } else {
        // Nested containers carry no margin of their own. A declared `width=`/
        // `height=` outranks what is inside, for a container as much as for a
        // leaf: a 150px detail pane is 150px whether it holds one label or six.
        let node = tree.node(id);
        let (w, h) = natural_size_cached(tree, id, 0, cache, backend);
        (
            node.fixed_width
                .unwrap_or_else(|| w.max(node.min_width.unwrap_or(0))),
            node.fixed_height
                .unwrap_or_else(|| h.max(node.min_height.unwrap_or(0))),
        )
    }
}

/// A widget hidden by an `if=` condition takes no space at all, the way
/// `QLayout` skips hidden widgets — otherwise it would leave a permanent gap
/// where it would have been.
fn is_hidden(tree: &WidgetTree, id: EltId) -> bool {
    matches!(
        tree.node(id).get_prop(crate::types::PropKind::Visible),
        Some(crate::types::PropValue::Bool(false))
    )
}

fn visible_children(tree: &WidgetTree, id: EltId) -> Vec<EltId> {
    tree.children(id)
        .into_iter()
        .filter(|&c| !is_hidden(tree, c) && tree.node(c).table_cell.is_none())
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Axis {
    Hor,
    Vert,
}

/// Whether `id` wants the surplus along `axis` *first* — the one and only
/// question a size policy answers. It does not decide whether a widget may grow
/// at all: a layout where nothing expands shares the surplus among everything,
/// which is `distribute`'s business rather than this one's.
///
/// The template's own word comes first. Failing that, a `width=`/`height=` pins
/// the axis the way `QWidget::setFixedWidth` does, and a container takes whatever
/// its children take (`QLayout::expandingDirections`) rather than a policy of its
/// own. Only a leaf falls back to the default its `WidgetKind` carries.
fn expands(tree: &WidgetTree, id: EltId, axis: Axis, mobile: bool) -> bool {
    let node = tree.node(id);
    let (declared, explicit, fixed) = match axis {
        Axis::Hor => (node.hor_policy, node.hor_policy_explicit, node.fixed_width),
        Axis::Vert => (
            node.vert_policy,
            node.vert_policy_explicit,
            node.fixed_height,
        ),
    };
    if explicit {
        return declared == Policy::Expanding;
    }
    if fixed.is_some() {
        return false;
    }
    if node.kind == crate::tree::WidgetKind::Spacer {
        // A spacer follows its stack's main axis: horizontal inside an HStack,
        // vertical inside a VStack. Letting it expand across the other axis
        // makes every HStack containing a spacer grow vertically, which in
        // turn stretches sibling buttons and header/footer rows.
        let tag = tree
            .parent(id)
            .and_then(|parent| tree.node(parent).tag.as_deref());
        return match (tag, axis) {
            (Some("HStack"), Axis::Hor) | (Some("VStack"), Axis::Vert) => true,
            (Some("HStack"), Axis::Vert) | (Some("VStack"), Axis::Hor) => false,
            _ => declared == Policy::Expanding,
        };
    }
    if node.kind == crate::tree::WidgetKind::Splitter && mobile {
        // Mobile splitters fill the available viewport on both axes so their
        // panes can share the area; per-pane fixed sizes and explicit
        // non-expanding policies are preserved by `layout_node`. Desktop keeps
        // the historical policy defaults and child-derived expansion. An
        // explicit size policy or fixed size still wins.
        return true;
    }
    let children = visible_children(tree, id);
    if children.is_empty() {
        return declared == Policy::Expanding;
    }
    children.iter().any(|&c| expands(tree, c, axis, mobile))
}

/// Which columns and rows take the surplus: a track expands if a child sitting in
/// it does. A child spanning several columns marks them only when none of them
/// expands already — otherwise a full-width toolbar would drag every column it
/// crosses along with it, including ones pinned to a fixed width.
fn expanding_tracks(
    tree: &WidgetTree,
    children: &[EltId],
    cells: &[(usize, usize, usize)],
    n_rows: usize,
    n_cols: usize,
    mobile: bool,
) -> (Vec<bool>, Vec<bool>) {
    let mut col_expanding = vec![false; n_cols];
    for (i, &(_, col, colspan)) in cells.iter().enumerate() {
        if colspan == 1 && expands(tree, children[i], Axis::Hor, mobile) {
            col_expanding[col] = true;
        }
    }
    for (i, &(_, col, colspan)) in cells.iter().enumerate() {
        if colspan > 1 && expands(tree, children[i], Axis::Hor, mobile) {
            let span_end = (col + colspan).min(n_cols);
            if !col_expanding[col..span_end].iter().any(|&e| e) {
                for c in col..span_end {
                    col_expanding[c] = true;
                }
            }
        }
    }

    // Rows never span, so one pass covers them.
    let mut row_expanding = vec![false; n_rows];
    for (i, &(row, _, _)) in cells.iter().enumerate() {
        if expands(tree, children[i], Axis::Vert, mobile) {
            row_expanding[row] = true;
        }
    }

    (row_expanding, col_expanding)
}

/// Hand `surplus` to the tracks flagged in `expanding`, evenly, with the
/// division's remainder going to the last of them so the content ends flush.
///
/// When no track expands they all share it instead, as `QLayout` does: the
/// surplus belongs to the content either way, and a policy only decides who gets
/// it *first*. Dropping it would leave a layout of nothing but `Minimum` widgets
/// packed into a corner of whatever space it was given. Mobile backends pass
/// `share_without_expanding = false` instead so those widgets stay compact.
fn distribute(tracks: &mut [i32], expanding: &[bool], surplus: i32, share_without_expanding: bool) {
    if surplus <= 0 || tracks.is_empty() {
        return;
    }
    let any_expanding = expanding.iter().any(|&e| e);
    if !any_expanding && !share_without_expanding {
        return;
    }
    let share_all = !any_expanding;
    let takes = |i: usize| share_all || expanding[i];

    let count = (0..tracks.len()).filter(|&i| takes(i)).count() as i32;
    let each = surplus / count;
    let last = (0..tracks.len()).rposition(|i| takes(i)).unwrap();
    for (i, track) in tracks.iter_mut().enumerate() {
        if takes(i) {
            *track += each;
            if i == last {
                *track += surplus - each * count;
            }
        }
    }
}

/// Take `deficit` away from tracks that take part, stopping each track at its
/// floor, and return whatever deficit could not be absorbed. Mirrors
/// [`distribute`] for a window smaller than the natural content.
fn shrink_tracks_matching<F>(tracks: &mut [i32], floors: &[i32], deficit: i32, takes: F) -> i32
where
    F: Fn(usize) -> bool,
{
    let mut remaining = deficit;
    while remaining > 0 {
        let takers: Vec<usize> = (0..tracks.len())
            .filter(|&i| takes(i) && tracks[i] > floors[i].max(0))
            .collect();
        if takers.is_empty() {
            break;
        }
        let count = takers.len() as i32;
        let base = remaining / count;
        let extra = remaining % count;
        let before = remaining;
        for (k, &i) in takers.iter().enumerate() {
            let want = base + if (k as i32) < extra { 1 } else { 0 };
            if want <= 0 {
                continue;
            }
            let take = want.min(tracks[i] - floors[i].max(0)).max(0);
            tracks[i] -= take;
            remaining -= take;
            if remaining == 0 {
                break;
            }
        }
        if remaining == before {
            break;
        }
    }
    remaining
}

/// Take `deficit` away from expanding tracks (or all tracks when none
/// expands), stopping each track at its floor. On mobile backends with
/// `shrink_unexpanded`, expanding tracks give up space first and non-expanding
/// tracks shrink toward their min hints only if the overflow remains.
fn shrink_tracks(
    tracks: &mut [i32],
    expanding: &[bool],
    floors: &[i32],
    deficit: i32,
    shrink_unexpanded: bool,
) {
    if deficit <= 0 || tracks.is_empty() {
        return;
    }
    if !shrink_unexpanded {
        let share_all = !expanding.iter().any(|&e| e);
        let takes = |i: usize| share_all || expanding[i];
        let _ = shrink_tracks_matching(tracks, floors, deficit, takes);
        return;
    }
    let mut remaining = deficit;
    if expanding.iter().any(|&e| e) {
        remaining = shrink_tracks_matching(tracks, floors, remaining, |i| expanding[i]);
    }
    if remaining > 0 {
        let _ = shrink_tracks_matching(tracks, floors, remaining, |i| !expanding[i]);
    }
}

/// Split `usable` among a table's columns in proportion to `weights`, exactly: the
/// widths always sum to `usable`, which is what keeps a table's columns filling their
/// width with no gap on the right and no horizontal scrollbar to reach the last one.
///
/// The division's remainder goes to the last column taking any space, the same way
/// [`distribute`] ends its content flush. A column asking for nothing gets nothing —
/// but a table where *nobody* asks divides evenly rather than collapsing, since the
/// width has to go somewhere either way.
///
/// Kept here rather than in the backend that calls it because it is the whole of the
/// decision; a port only reads the width it has and applies what comes back.
pub fn column_widths(weights: &[i32], usable: i32) -> Vec<i32> {
    if weights.is_empty() || usable <= 0 {
        return vec![0; weights.len()];
    }
    // A negative weight is a nonsense a template can express; read it as "none".
    let mut shares: Vec<i64> = weights.iter().map(|&w| w.max(0) as i64).collect();
    let mut total: i64 = shares.iter().sum();
    if total == 0 {
        shares = vec![1; weights.len()];
        total = weights.len() as i64;
    }

    // Widened to `i64` first: a weight near `i32::MAX` times a plausible width is
    // past what an `i32` holds, and the ratio it stands for is perfectly ordinary.
    let mut widths: Vec<i32> = shares
        .iter()
        .map(|&w| (w * usable as i64 / total) as i32)
        .collect();
    let assigned: i32 = widths.iter().sum();
    let last = shares
        .iter()
        .rposition(|&w| w > 0)
        .expect("a positive share");
    widths[last] += usable - assigned;
    widths
}

fn spacing_of(node: &crate::tree::Node) -> i32 {
    node.get_prop(crate::types::PropKind::Spacing)
        .and_then(|v| match v {
            crate::types::PropValue::Int(n) => Some(*n as i32),
            _ => None,
        })
        .unwrap_or(4)
}

/// Assign each child a (row, column, colspan) cell: explicit for `Grid`,
/// single row for `HStack`, single column for `VStack` (the default).
fn cell_placements(tree: &WidgetTree, id: EltId, children: &[EltId]) -> Vec<(usize, usize, usize)> {
    let tag = tree.node(id).tag.as_deref().unwrap_or("VStack");
    match tag {
        "Grid" => children
            .iter()
            .map(|&c| {
                let p = tree.node(c).placement;
                (p.row, p.column, p.colspan.max(1))
            })
            .collect(),
        "HStack" => children
            .iter()
            .enumerate()
            .map(|(i, _)| (0, i, 1))
            .collect(),
        "Splitter" => {
            let horizontal = matches!(
                tree.get_prop(id, crate::types::PropKind::Orientation),
                Some(crate::types::PropValue::Bool(true))
            );
            if horizontal {
                children
                    .iter()
                    .enumerate()
                    .map(|(i, _)| (0, i, 1))
                    .collect()
            } else {
                children
                    .iter()
                    .enumerate()
                    .map(|(i, _)| (i, 0, 1))
                    .collect()
            }
        }
        _ => children
            .iter()
            .enumerate()
            .map(|(i, _)| (i, 0, 1))
            .collect(),
    }
}

fn grid_extent(cells: &[(usize, usize, usize)]) -> (usize, usize) {
    let rows = cells.iter().map(|(r, _, _)| *r).max().unwrap_or(0) + 1;
    let cols = cells.iter().map(|(_, c, _)| *c).max().unwrap_or(0) + 1;
    (rows, cols)
}

/// Natural width per column and height per row: the widest/tallest single-cell
/// child, with a spanning child's excess given to the expanding columns it covers
/// — a column pinned to a fixed width is not widened to fit something laid across
/// it. A span holding no expanding column spreads the excess over all of them,
/// which is `distribute`'s own rule and needs nothing said here.
fn natural_tracks(
    cells: &[(usize, usize, usize)],
    sizes: &[(i32, i32)],
    col_expanding: &[bool],
    n_rows: usize,
    n_cols: usize,
) -> (Vec<i32>, Vec<i32>) {
    let mut col_natural = vec![0i32; n_cols];
    for (i, &(_, col, colspan)) in cells.iter().enumerate() {
        if colspan == 1 {
            col_natural[col] = col_natural[col].max(sizes[i].0);
        }
    }
    for (i, &(_, col, colspan)) in cells.iter().enumerate() {
        if colspan > 1 {
            let span_end = (col + colspan).min(n_cols);
            let current_span: i32 = col_natural[col..span_end].iter().sum();
            if sizes[i].0 > current_span {
                let excess = sizes[i].0 - current_span;
                // Spanning child excess is natural measurement, not window
                // surplus: share it over the covered columns as before.
                distribute(
                    &mut col_natural[col..span_end],
                    &col_expanding[col..span_end],
                    excess,
                    true,
                );
            }
        }
    }

    let mut row_natural = vec![0i32; n_rows];
    for (i, &(row, _, _)) in cells.iter().enumerate() {
        row_natural[row] = row_natural[row].max(sizes[i].1);
    }

    (col_natural, row_natural)
}

fn layout_node(
    tree: &WidgetTree,
    id: EltId,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    margin: i32,
    backend: &dyn Services,
    cache: &mut LayoutCache,
    out: &mut Vec<(EltId, Rect)>,
) {
    let node = tree.node(id);
    out.push((
        id,
        Rect {
            x,
            y,
            width: w,
            height: h,
        },
    ));

    // Hidden children are skipped entirely: no cell, no spacing, no geometry.
    let children = visible_children(tree, id);
    if children.is_empty() {
        return;
    }

    let inner_x = x + margin;
    let inner_y = y + margin;
    let inner_w = (w - 2 * margin).max(0);
    let inner_h = (h - 2 * margin).max(0);

    let spacing = spacing_of(node);

    // Assign each child to (row, col, colspan)
    let cells = cell_placements(tree, id, &children);
    let (n_rows, n_cols) = grid_extent(&cells);

    // Measure children
    let size_hints: Vec<(i32, i32)> = children
        .iter()
        .map(|&c| measure_cached(tree, c, cache, backend))
        .collect();

    let mobile_shrink = backend.layout_shrinks_unexpanded_tracks();
    // Who wants the surplus is settled before anything is sized: the naturals of a
    // spanning child depend on it.
    let (mut row_expanding, mut col_expanding) =
        expanding_tracks(tree, &children, &cells, n_rows, n_cols, mobile_shrink);
    if mobile_shrink && tree.node(id).kind == crate::tree::WidgetKind::Splitter {
        // On mobile a splitter's default panes share the whole filled splitter
        // instead of collapsing onto their natural text widths. Panes with an
        // explicit non-expanding policy or a fixed width/height keep their
        // measured size; explicit Expanding panes already have their flag set.
        for (i, &child) in children.iter().enumerate() {
            let child_node = tree.node(child);
            let (row, col, _) = cells[i];
            if child_node.fixed_width.is_none() && !child_node.hor_policy_explicit {
                col_expanding[col] = true;
            }
            if child_node.fixed_height.is_none() && !child_node.vert_policy_explicit {
                row_expanding[row] = true;
            }
        }
    }
    let (col_natural, row_natural) =
        natural_tracks(&cells, &size_hints, &col_expanding, n_rows, n_cols);

    // Every track keeps its natural size; leftover goes to the expanding ones
    // (or to all when none expands, matching QLayout). Mobile backends leave
    // the surplus unassigned when nothing expands so compact stacks stay at
    // their natural size. When the window is smaller than the natural content,
    // tracks absorb the deficit down to their floor instead of letting the
    // right/bottom content clip off-screen. Floors are computed only when an
    // axis actually overflows.
    //
    // Desktop floors keep non-expanding children at their natural size; mobile
    // backends let them shrink toward their queried MinSizeHint instead.
    let share_surplus = backend.layout_shares_surplus_without_expanding();
    let col_spacing = spacing * (n_cols as i32 - 1).max(0);
    let col_total: i32 = col_natural.iter().sum();
    let col_avail = inner_w - col_spacing;
    let col_overflow = col_total > col_avail;

    let row_spacing = spacing * (n_rows as i32 - 1).max(0);
    let row_total: i32 = row_natural.iter().sum();
    let row_avail = inner_h - row_spacing;
    let row_overflow = row_total > row_avail;

    let (col_floors, row_floors) = if col_overflow || row_overflow {
        let min_hints: Vec<(i32, i32)> = children
            .iter()
            .enumerate()
            .map(|(i, &c)| {
                let (mw, mh) = minimum_size_cached(tree, c, 0, cache, backend);
                let (nw, nh) = size_hints[i];
                (
                    if mobile_shrink || expands(tree, c, Axis::Hor, mobile_shrink) {
                        mw
                    } else {
                        nw
                    },
                    if mobile_shrink || expands(tree, c, Axis::Vert, mobile_shrink) {
                        mh
                    } else {
                        nh
                    },
                )
            })
            .collect();
        natural_tracks(&cells, &min_hints, &col_expanding, n_rows, n_cols)
    } else {
        (Vec::new(), Vec::new())
    };

    let mut col_widths = col_natural.clone();
    if col_overflow {
        shrink_tracks(
            &mut col_widths,
            &col_expanding,
            &col_floors,
            col_total - col_avail,
            mobile_shrink,
        );
    } else {
        distribute(
            &mut col_widths,
            &col_expanding,
            (col_avail - col_total).max(0),
            share_surplus,
        );
    }

    let mut row_heights = row_natural.clone();
    if row_overflow {
        shrink_tracks(
            &mut row_heights,
            &row_expanding,
            &row_floors,
            row_total - row_avail,
            mobile_shrink,
        );
    } else {
        distribute(
            &mut row_heights,
            &row_expanding,
            (row_avail - row_total).max(0),
            share_surplus,
        );
    }

    // Compute column x-positions (with spacing between non-zero columns)
    let mut col_x = vec![0i32; n_cols];
    let mut cx = inner_x;
    for c in 0..n_cols {
        col_x[c] = cx;
        cx += col_widths[c];
        if c + 1 < n_cols && col_widths[c] > 0 {
            cx += spacing;
        }
    }

    // Compute row y-positions
    let mut row_y = vec![0i32; n_rows];
    let mut ry = inner_y;
    for r in 0..n_rows {
        row_y[r] = ry;
        ry += row_heights[r];
        if r + 1 < n_rows && row_heights[r] > 0 {
            ry += spacing;
        }
    }

    // Position each child
    for (i, &child_id) in children.iter().enumerate() {
        let (row, col, colspan) = cells[i];
        let span_end = (col + colspan).min(n_cols);
        let mut cw: i32 =
            col_widths[col..span_end].iter().sum::<i32>() + spacing * (colspan as i32 - 1).max(0);
        let mut ch = row_heights[row];
        let mut cx = col_x[col];
        let mut cy = row_y[row];

        // A fixed size is a *request*, not the cell: a 30x30 toolbar button or a
        // 24px separator inside a 40px row keeps its size and centres in the track
        // the layout gave it, the way a QLayout aligns a fixed-size item. Without
        // this the whole row's height would be forced on every leaf in it.
        let node = tree.node(child_id);
        if tree.node(id).fixed_align_center {
            let pinned_hor = !(node.hor_policy_explicit && node.hor_policy == Policy::Expanding);
            let pinned_vert = !(node.vert_policy_explicit && node.vert_policy == Policy::Expanding);
            // A fixed size is the obvious target. A minimum-constrained child is
            // aligned at its measured size (which already includes the floor),
            // so a style whose natural height is larger than the floor — Breeze
            // versus Fusion, say — still gets the height it asked for.
            let pin_w = node
                .fixed_width
                .or_else(|| node.min_width.map(|_| size_hints[i].0));
            // A fixed or minimum size is a request. So is the measured size of
            // any child that has not explicitly opted into expanding: that is
            // what makes a centered row align a label or a native combo box,
            // whose real height is smaller than the row, instead of stretching
            // it to the whole track.
            let pin_h = node
                .fixed_height
                .or_else(|| node.min_height.map(|_| size_hints[i].1))
                .or_else(|| pinned_vert.then_some(size_hints[i].1));
            if let Some(w) = pin_w {
                if pinned_hor && w < cw {
                    cx += (cw - w) / 2;
                    cw = w;
                }
            }
            if let Some(h) = pin_h {
                if pinned_vert && h < ch {
                    cy += (ch - h) / 2;
                    ch = h;
                }
            }
        }
        layout_node(tree, child_id, cx, cy, cw, ch, 0, backend, cache, out);
    }
}
