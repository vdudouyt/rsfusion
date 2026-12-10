use crate::ports::Services;
use crate::tree::{EltId, WidgetTree};
use crate::types::{Policy, QueryKind, Rect};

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
    let mut rects = Vec::new();
    layout_node(
        tree, root, 0, 0, avail_w, avail_h, margin, backend, &mut rects,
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
    let node = tree.node(id);
    let children = visible_children(tree, id);

    if children.is_empty() {
        return leaf_size(tree, id, backend);
    }

    let cells = cell_placements(tree, id, &children);
    let (n_rows, n_cols) = grid_extent(&cells);
    let sizes: Vec<(i32, i32)> = children
        .iter()
        .map(|&c| measure(tree, c, backend))
        .collect();

    let (_, col_expanding) = expanding_tracks(tree, &children, &cells, n_rows, n_cols);
    let (col_natural, row_natural) = natural_tracks(&cells, &sizes, &col_expanding, n_rows, n_cols);
    let spacing = spacing_of(node);

    let w = col_natural.iter().sum::<i32>() + spacing * (n_cols as i32 - 1).max(0) + 2 * margin;
    let h = row_natural.iter().sum::<i32>() + spacing * (n_rows as i32 - 1).max(0) + 2 * margin;
    (w, h)
}

/// How much space a child wants. A widget that holds other widgets has no Qt
/// layout of its own, so Qt reports no useful hint for it — its size comes from
/// what is inside. Only leaves are measured natively.
fn measure(tree: &WidgetTree, id: EltId, backend: &dyn Services) -> (i32, i32) {
    if is_hidden(tree, id) {
        return (0, 0);
    }
    if visible_children(tree, id).is_empty() {
        leaf_size(tree, id, backend)
    } else {
        // Nested containers carry no margin of their own. A declared `width=`/
        // `height=` outranks what is inside, for a container as much as for a
        // leaf: a 150px detail pane is 150px whether it holds one label or six.
        let node = tree.node(id);
        let (w, h) = natural_size(tree, id, 0, backend);
        (
            node.fixed_width
                .unwrap_or_else(|| w.max(node.min_width.unwrap_or(0))),
            node.fixed_height
                .unwrap_or_else(|| h.max(node.min_height.unwrap_or(0))),
        )
    }
}

fn leaf_size(tree: &WidgetTree, id: EltId, backend: &dyn Services) -> (i32, i32) {
    let node = tree.node(id);
    let (w, h) = backend.query(id, QueryKind::SizeHint);
    (
        node.fixed_width
            .unwrap_or_else(|| w.max(node.min_width.unwrap_or(0))),
        node.fixed_height
            .unwrap_or_else(|| h.max(node.min_height.unwrap_or(0))),
    )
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
fn expands(tree: &WidgetTree, id: EltId, axis: Axis) -> bool {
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
    let children = visible_children(tree, id);
    if children.is_empty() {
        return declared == Policy::Expanding;
    }
    children.iter().any(|&c| expands(tree, c, axis))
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
) -> (Vec<bool>, Vec<bool>) {
    let mut col_expanding = vec![false; n_cols];
    for (i, &(_, col, colspan)) in cells.iter().enumerate() {
        if colspan == 1 && expands(tree, children[i], Axis::Hor) {
            col_expanding[col] = true;
        }
    }
    for (i, &(_, col, colspan)) in cells.iter().enumerate() {
        if colspan > 1 && expands(tree, children[i], Axis::Hor) {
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
        if expands(tree, children[i], Axis::Vert) {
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
/// packed into a corner of whatever space it was given.
fn distribute(tracks: &mut [i32], expanding: &[bool], surplus: i32) {
    if surplus <= 0 || tracks.is_empty() {
        return;
    }
    let share_all = !expanding.iter().any(|&e| e);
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
                distribute(
                    &mut col_natural[col..span_end],
                    &col_expanding[col..span_end],
                    excess,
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
        .map(|&c| measure(tree, c, backend))
        .collect();

    // Who wants the surplus is settled before anything is sized: the naturals of a
    // spanning child depend on it.
    let (row_expanding, col_expanding) = expanding_tracks(tree, &children, &cells, n_rows, n_cols);
    let (col_natural, row_natural) =
        natural_tracks(&cells, &size_hints, &col_expanding, n_rows, n_cols);

    // Every track keeps its natural size; the leftover goes to the expanding ones,
    // or to all of them when none expands.
    let col_spacing = spacing * (n_cols as i32 - 1).max(0);
    let col_surplus = (inner_w - col_spacing - col_natural.iter().sum::<i32>()).max(0);
    let mut col_widths = col_natural.clone();
    distribute(&mut col_widths, &col_expanding, col_surplus);

    let row_spacing = spacing * (n_rows as i32 - 1).max(0);
    let row_surplus = (inner_h - row_spacing - row_natural.iter().sum::<i32>()).max(0);
    let mut row_heights = row_natural.clone();
    distribute(&mut row_heights, &row_expanding, row_surplus);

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
        layout_node(tree, child_id, cx, cy, cw, ch, 0, backend, out);
    }
}
