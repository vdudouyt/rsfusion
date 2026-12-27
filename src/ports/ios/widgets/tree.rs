//! `<Tree>` — a `UIScrollView` outline list built from native row/cell views.
//!
//! Rows arrive as `[depth, cell0, cell1, …]`; the first cell is the nesting
//! level, the rest are the visible columns. Columns arrive under `Tabs` as
//! `[name, weight, …]`, the same message the Qt/AppKit tree uses. The hierarchy
//! is built with the same stack algorithm as the AppKit outline and every
//! parent is open, so the visible rows are the built nodes in order.
//!
//! Selections and row callbacks are expressed in top-level row indexes, not
//! visible rows: selecting any descendant maps back to the top-level row that
//! owns it, exactly like Qt's `tree_top_level_row`/the AppKit tree port. The
//! first column is indented 16pt per depth level; cells support the same
//! decoration markup as the table.
//!
//! Taps, double taps and long presses are gesture recognizers on the scroll
//! view with `cancelsTouchesInView = false`, so scrolling and touch inertia
//! work normally. Callback bodies are wrapped in `guard_callback`.

use std::cell::RefCell;
use std::collections::HashMap;

use super::super::targets::{self, CallbackContext};
use super::super::{support, IosBackend};
use super::grid::{self, HEADER_HEIGHT};
use crate::tree::{EltId, Event};
use crate::types::{Color, PropKind, PropValue, QueryKind};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSObject, NSObjectProtocol};
use objc2_ui_kit::{
    NSTextAlignment, UIColor, UIControl, UIGestureRecognizer, UIGestureRecognizerDelegate,
    UIGestureRecognizerState, UILongPressGestureRecognizer, UIScrollView,
    UIScrollViewContentInsetAdjustmentBehavior, UIScrollViewDelegate, UITapGestureRecognizer,
    UITouch, UIView, UIViewAutoresizing,
};

const INDENT_PER_LEVEL: f64 = 16.0;

/// One column as declared by `<Column name="…" weight="…"/>`.
#[derive(Clone)]
struct ColumnSpec {
    name: String,
    weight: f64,
}

/// One row of the model tree.
#[derive(Clone)]
struct Node {
    cells: Vec<String>,
    depth: usize,
    /// Zero-based top-level root this node hangs from.
    top: usize,
}

struct TreeState {
    nodes: Vec<Node>,
    roots: Vec<usize>,
    columns: Vec<ColumnSpec>,
    /// Widest row seen, in cells after the depth cell.
    widest: usize,
    column_count: usize,
    no_selection: bool,
    header: bool,
    show_grid: bool,
    row_height: f64,
    scrollbar: bool,
    /// Tree-level colours from `fgcolor=`/`bgcolor=`; cell markup overrides
    /// them per cell.
    fg: Option<Color>,
    bg: Option<Color>,
    /// Selected visible row indexes (which equal node indexes while every
    /// parent is open).
    selected_nodes: Vec<usize>,
    document: Option<Retained<UIView>>,
    header_view: Option<Retained<UIView>>,
    row_views: Vec<Retained<UIView>>,
    widths: Vec<f64>,
    doc_width: f64,
}

impl TreeState {
    fn new() -> Self {
        Self {
            nodes: Vec::new(),
            roots: Vec::new(),
            columns: Vec::new(),
            widest: 0,
            column_count: 0,
            no_selection: false,
            header: true,
            // AppKit's outline starts without alternating row colours; the
            // ShowGrid prop is what turns them on.
            show_grid: false,
            // Match the table's 44pt touch-target rows by default; an explicit
            // `rowheight=` still overrides it.
            row_height: 44.0,
            scrollbar: true,
            fg: None,
            bg: None,
            selected_nodes: Vec::new(),
            document: None,
            header_view: None,
            row_views: Vec::new(),
            widths: Vec::new(),
            doc_width: 0.0,
        }
    }
}

thread_local! {
    /// The model and native view bookkeeping of each live tree. An arena slot
    /// can be reused after its node is destroyed, so `create` starts a fresh
    /// entry; destroyed widgets remove theirs in the backend's destroy hook.
    static TREES: RefCell<HashMap<EltId, TreeState>> = RefCell::new(HashMap::new());
}

fn with_state<R>(id: EltId, f: impl FnOnce(&mut TreeState) -> R) -> R {
    TREES.with(|trees| {
        let mut trees = trees.borrow_mut();
        if !trees.contains_key(&id) {
            trees.insert(id, TreeState::new());
        }
        f(trees.get_mut(&id).expect("just inserted"))
    })
}

struct TreeTargetIvars {
    context: CallbackContext,
    id: EltId,
}

define_class!(
    /// Gesture target and scroll delegate of one tree.
    // SAFETY: NSObject has no subclassing requirements, the class has no
    // `Drop`, and UIKit drives gestures/delegates on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = TreeTargetIvars]
    struct TreeTarget;

    impl TreeTarget {
        #[unsafe(method(rowTapped:))]
        fn row_tapped(&self, sender: &UITapGestureRecognizer) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| self.handle_tap(sender, false));
        }

        #[unsafe(method(rowDoubleTapped:))]
        fn row_double_tapped(&self, sender: &UITapGestureRecognizer) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| self.handle_tap(sender, true));
        }

        #[unsafe(method(rowLongPressed:))]
        fn row_long_pressed(&self, sender: &UILongPressGestureRecognizer) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                if sender.state() != UIGestureRecognizerState::Began {
                    return;
                }
                let Some(view) = sender.view() else {
                    return;
                };
                let Some(scroll) = view.downcast_ref::<UIScrollView>() else {
                    return;
                };
                let point = sender.locationInView(Some(&*view));
                let offset = scroll.contentOffset();
                let id = self.ivars().id;
                let row = TREES.with(|trees| {
                    let trees = trees.borrow();
                    let state = trees.get(&id)?;
                    if state.header
                        && point.y >= offset.y
                        && point.y < offset.y + HEADER_HEIGHT
                    {
                        return None;
                    }
                    hit_node(state, point.y).and_then(|index| {
                        state.nodes.get(index).map(|node| node.top)
                    })
                });
                self.ivars().context.with(|backend| {
                    if backend.is_echoing() {
                        return;
                    }
                    backend.fire_event(
                        id,
                        Event::ContextMenuRequest {
                            row,
                            x: Some(point.x.round() as i32),
                            y: Some(point.y.round() as i32),
                        },
                    );
                });
            });
        }
    }

    unsafe impl UIScrollViewDelegate for TreeTarget {
        #[unsafe(method(scrollViewDidScroll:))]
        fn scroll_view_did_scroll(&self, scroll_view: &UIScrollView) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                pin_header(self.ivars().id, scroll_view);
            });
        }
    }

    unsafe impl UIGestureRecognizerDelegate for TreeTarget {
        #[unsafe(method(gestureRecognizer:shouldReceiveTouch:))]
        fn should_receive_touch(
            &self,
            _recognizer: &UIGestureRecognizer,
            touch: &UITouch,
        ) -> bool {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback_value(|| true, || {
                let mut view = touch.view();
                while let Some(current) = view {
                    if current.downcast_ref::<UIControl>().is_some() {
                        return false;
                    }
                    view = current.superview();
                }
                true
            })
        }
    }

    unsafe impl NSObjectProtocol for TreeTarget {}
);

impl TreeTarget {
    fn new(mtm: MainThreadMarker, backend: *mut IosBackend, id: EltId) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(TreeTargetIvars {
            context: CallbackContext::new(backend),
            id,
        });
        unsafe { msg_send![super(this), init] }
    }

    fn set_backend(&self, backend: *mut IosBackend) {
        self.ivars().context.set(backend);
    }

    fn clear_backend(&self) {
        self.ivars().context.clear();
    }

    fn handle_tap(&self, sender: &UITapGestureRecognizer, double: bool) {
        let Some(view) = sender.view() else {
            return;
        };
        let Some(scroll) = view.downcast_ref::<UIScrollView>() else {
            return;
        };
        let point = sender.locationInView(Some(&*view));
        let offset = scroll.contentOffset();
        let id = self.ivars().id;

        enum TapTarget {
            Header(Option<usize>),
            Row {
                row: Option<usize>,
                no_selection: bool,
            },
        }

        let target = TREES.with(|trees| {
            let trees = trees.borrow();
            let state = trees.get(&id)?;
            if state.header && point.y >= offset.y && point.y < offset.y + HEADER_HEIGHT {
                return Some(TapTarget::Header(header_column_at(state, point.x)));
            }
            Some(TapTarget::Row {
                row: hit_node(state, point.y),
                no_selection: state.no_selection,
            })
        });
        let Some(target) = target else {
            return;
        };
        match target {
            TapTarget::Header(Some(column)) => {
                self.ivars().context.with(|backend| {
                    if backend.is_echoing() {
                        return;
                    }
                    backend.fire_event(id, Event::HeaderClicked(column));
                });
            }
            TapTarget::Header(None) => {}
            TapTarget::Row {
                row: Some(row),
                no_selection,
            } => {
                let Some(echoing) = self.ivars().context.with(|backend| backend.is_echoing())
                else {
                    return;
                };
                if echoing {
                    return;
                }

                // AppKit's outline view updates its selection in `super
                // mouseDown:` before the click is reported. Do the same: the
                // selection change (if any) is reported first, then the
                // RowClicked/RowDoubleClicked event with the top-level row.
                if !no_selection {
                    let changed = TREES.with(|trees| {
                        let mut trees = trees.borrow_mut();
                        let Some(state) = trees.get_mut(&id) else {
                            return false;
                        };
                        if row >= state.nodes.len() {
                            return false;
                        }
                        if state.selected_nodes == vec![row] {
                            return false;
                        }
                        state.selected_nodes = vec![row];
                        true
                    });
                    if changed {
                        update_tree_selection(id);
                        let rows = selected_top_rows(id);
                        self.ivars().context.with(|backend| {
                            if backend.is_echoing() {
                                return;
                            }
                            backend.fire_event(id, Event::SelectionChanged(rows));
                        });
                    }
                }

                let top = TREES.with(|trees| {
                    let trees = trees.borrow();
                    let state = trees.get(&id)?;
                    state.nodes.get(row).map(|node| node.top)
                });
                let Some(top) = top else {
                    return;
                };
                self.ivars().context.with(|backend| {
                    if backend.is_echoing() {
                        return;
                    }
                    if double {
                        backend.fire_event(id, Event::RowDoubleClicked(top));
                    } else {
                        backend.fire_event(id, Event::RowClicked(top));
                    }
                });
            }
            TapTarget::Row {
                row: None,
                no_selection,
            } => {
                let Some(echoing) = self.ivars().context.with(|backend| backend.is_echoing())
                else {
                    return;
                };
                if echoing || no_selection {
                    return;
                }
                // Clicking below the last row clears an outline selection and
                // reports the empty top-level row set, like AppKit/Qt.
                let cleared = TREES.with(|trees| {
                    let mut trees = trees.borrow_mut();
                    let Some(state) = trees.get_mut(&id) else {
                        return false;
                    };
                    if state.selected_nodes.is_empty() {
                        return false;
                    }
                    state.selected_nodes.clear();
                    true
                });
                if cleared {
                    update_tree_selection(id);
                    self.ivars().context.with(|backend| {
                        if backend.is_echoing() {
                            return;
                        }
                        backend.fire_event(id, Event::SelectionChanged(Vec::new()));
                    });
                }
            }
        }
    }
}

targets::impl_backend_callback!(TreeTarget);

fn parse_columns(columns: &[Vec<String>]) -> Vec<ColumnSpec> {
    columns
        .iter()
        .map(|column| ColumnSpec {
            name: column.first().cloned().unwrap_or_default(),
            weight: column
                .get(1)
                .and_then(|weight| weight.trim().parse::<f64>().ok())
                .filter(|weight| *weight > 0.0)
                .unwrap_or(1.0),
        })
        .collect()
}

/// Build the arena. `stack[n]` is the most recent node at depth n, so a row at
/// depth n+1 can be attached to it; `tops[n]` is the top-level row that node
/// belongs to, inherited by all its descendants.
fn build_nodes(rows: &[Vec<String>]) -> (Vec<Node>, Vec<usize>, usize) {
    let mut nodes: Vec<Node> = Vec::new();
    let mut roots = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    let mut tops: Vec<usize> = Vec::new();
    let mut next_top = 0usize;
    let mut widest = 0usize;

    for row in rows {
        let requested = row
            .first()
            .and_then(|depth| depth.trim().parse::<usize>().ok())
            .unwrap_or(0);
        // A malformed first row (or a depth gap) is clamped to the deepest
        // level that actually exists rather than dropped.
        let depth = requested.min(stack.len());
        let cells: Vec<String> = row.get(1..).unwrap_or(&[]).to_vec();
        widest = widest.max(cells.len());

        let top = if depth == 0 {
            next_top
        } else {
            tops[depth - 1]
        };
        let index = nodes.len();
        nodes.push(Node { cells, depth, top });
        if depth == 0 {
            roots.push(index);
        }

        stack.truncate(depth);
        tops.truncate(depth);
        stack.push(index);
        tops.push(top);
        if depth == 0 {
            next_top += 1;
        }
    }

    (nodes, roots, widest)
}

fn column_widths(specs: &[ColumnSpec], count: usize, available: f64) -> Vec<f64> {
    if count == 0 {
        return Vec::new();
    }
    let weights: Vec<f64> = (0..count)
        .map(|index| specs.get(index).map_or(1.0, |spec| spec.weight))
        .collect();
    let total: f64 = weights.iter().sum::<f64>().max(f64::MIN_POSITIVE);
    // Every column keeps a small floor; the intercell spacing is part of the
    // table's own geometry, so leave a couple of points per column for it.
    let usable = (available - 3.0 * count as f64).max(count as f64 * 24.0);
    weights
        .into_iter()
        .map(|weight| (usable * weight / total).max(24.0))
        .collect()
}

fn selected_top_rows(id: EltId) -> Vec<usize> {
    TREES.with(|trees| {
        let trees = trees.borrow();
        let Some(state) = trees.get(&id) else {
            return Vec::new();
        };
        let mut rows: Vec<usize> = state
            .selected_nodes
            .iter()
            .filter_map(|&index| state.nodes.get(index).map(|node| node.top))
            .collect();
        rows.sort_unstable();
        rows.dedup();
        rows
    })
}

fn hit_node(state: &TreeState, doc_y: f64) -> Option<usize> {
    let header = if state.header { HEADER_HEIGHT } else { 0.0 };
    if doc_y < header {
        return None;
    }
    let row_height = state.row_height.max(0.0);
    if row_height <= 0.0 {
        return None;
    }
    let row = ((doc_y - header) / row_height).floor();
    if row < 0.0 {
        return None;
    }
    let index = row as usize;
    (index < state.nodes.len()).then_some(index)
}

fn header_column_at(state: &TreeState, doc_x: f64) -> Option<usize> {
    let mut x = 0.0;
    for (index, width) in state.widths.iter().enumerate() {
        let width = width.max(0.0);
        if width > 0.0 && doc_x >= x && doc_x < x + width {
            return Some(index);
        }
        x += width;
    }
    None
}

struct LayoutData {
    nodes: Vec<Node>,
    columns: Vec<ColumnSpec>,
    column_count: usize,
    no_selection: bool,
    header: bool,
    show_grid: bool,
    row_height: f64,
    fg: Option<Color>,
    bg: Option<Color>,
    selected_nodes: Vec<usize>,
    document: Retained<UIView>,
    header_view: Retained<UIView>,
    old_rows: Vec<Retained<UIView>>,
}

fn take_layout_data(id: EltId) -> Option<LayoutData> {
    TREES.with(|trees| {
        let mut trees = trees.borrow_mut();
        let state = trees.get_mut(&id)?;
        let document = state.document.clone()?;
        let header_view = state.header_view.clone()?;
        Some(LayoutData {
            nodes: state.nodes.clone(),
            columns: state.columns.clone(),
            column_count: state.column_count,
            no_selection: state.no_selection,
            header: state.header,
            show_grid: state.show_grid,
            row_height: state.row_height,
            fg: state.fg,
            bg: state.bg,
            selected_nodes: state.selected_nodes.clone(),
            document,
            header_view,
            old_rows: std::mem::take(&mut state.row_views),
        })
    })
}

fn layout_tree(backend: &IosBackend, id: EltId, scroll: &UIScrollView) {
    let Some(data) = take_layout_data(id) else {
        return;
    };
    for row_view in &data.old_rows {
        row_view.removeFromSuperview();
        super::super::retire_native_object(row_view.clone());
    }
    let mtm = backend.mtm();
    let viewport = scroll.bounds().size;
    let widths = column_widths(&data.columns, data.column_count, viewport.width.max(0.0));
    let columns_width: f64 = widths.iter().map(|width| width.max(0.0)).sum();
    let doc_width = viewport.width.max(columns_width).max(0.0);
    let header_height = if data.header { HEADER_HEIGHT } else { 0.0 };
    let row_height = data.row_height.max(0.0);
    let content_height = header_height + row_height * data.nodes.len() as f64;
    let doc_height = content_height.max(viewport.height.max(0.0)).max(0.0);
    let content_y = scroll.contentOffset().y;

    data.header_view.setFrame(CGRect::new(
        CGPoint::new(0.0, content_y),
        CGSize::new(doc_width, header_height),
    ));
    data.header_view.setHidden(!data.header);
    if data.header {
        let labels: Vec<(String, NSTextAlignment)> = (0..data.column_count)
            .map(|index| {
                (
                    data.columns
                        .get(index)
                        .map_or(String::new(), |spec| spec.name.clone()),
                    NSTextAlignment::Left,
                )
            })
            .collect();
        grid::rebuild_header(
            &data.header_view,
            mtm,
            &labels,
            &widths,
            doc_width,
            header_height,
            data.show_grid,
            data.fg,
            data.bg,
        );
    }

    let mut row_views = Vec::with_capacity(data.nodes.len());
    for (index, node) in data.nodes.iter().enumerate() {
        let y = header_height + row_height * index as f64;
        let row_view = UIView::initWithFrame(
            mtm.alloc::<UIView>(),
            CGRect::new(CGPoint::new(0.0, y), CGSize::new(doc_width, row_height)),
        );
        row_view.setClipsToBounds(true);
        let selected = !data.no_selection && data.selected_nodes.contains(&index);
        if selected {
            row_view.setBackgroundColor(Some(&UIColor::secondarySystemFillColor()));
        } else if let Some(bg) = data.bg {
            row_view.setBackgroundColor(Some(&support::ui_color(bg)));
        } else if data.show_grid && index % 2 == 1 {
            row_view.setBackgroundColor(Some(&UIColor::systemGray6Color()));
        }
        let mut x = 0.0;
        for column in 0..data.column_count {
            let width = widths.get(column).copied().unwrap_or(0.0).max(0.0);
            if width <= 0.0 {
                continue;
            }
            let raw = node.cells.get(column).map(String::as_str).unwrap_or("");
            let markup = grid::parse_cell_markup(raw);
            let indent = if column == 0 {
                node.depth as f64 * INDENT_PER_LEVEL
            } else {
                0.0
            };
            let cell = grid::make_cell(
                mtm,
                width,
                row_height,
                &markup,
                NSTextAlignment::Left,
                false,
                indent,
                data.fg,
            );
            cell.setFrame(CGRect::new(
                CGPoint::new(x, 0.0),
                CGSize::new(width, row_height),
            ));
            row_view.addSubview(&cell);
            x += width;
        }
        data.document.addSubview(&row_view);
        row_views.push(row_view);
    }
    data.document.bringSubviewToFront(&data.header_view);

    if let Some(bg) = data.bg {
        data.document
            .setBackgroundColor(Some(&support::ui_color(bg)));
    } else {
        data.document
            .setBackgroundColor(Some(&UIColor::systemBackgroundColor()));
    }
    let document_size = CGSize::new(doc_width, doc_height);
    data.document
        .setFrame(CGRect::new(CGPoint::ZERO, document_size));
    scroll.setContentSize(document_size);
    scroll.setShowsHorizontalScrollIndicator(doc_width > viewport.width + 0.5);

    let max_x = (doc_width - viewport.width.max(0.0)).max(0.0);
    let max_y = (doc_height - viewport.height.max(0.0)).max(0.0);
    let offset = scroll.contentOffset();
    let x = offset.x.clamp(0.0, max_x);
    let y = offset.y.clamp(0.0, max_y);
    if (x - offset.x).abs() > 0.5 || (y - offset.y).abs() > 0.5 {
        scroll.setContentOffset(CGPoint::new(x, y));
    }
    if data.header {
        let offset = scroll.contentOffset();
        data.header_view.setFrame(CGRect::new(
            CGPoint::new(0.0, offset.y),
            CGSize::new(doc_width, header_height),
        ));
    }

    TREES.with(|trees| {
        if let Some(state) = trees.borrow_mut().get_mut(&id) {
            state.row_views = row_views;
            state.widths = widths;
            state.doc_width = doc_width;
        }
    });
}

fn pin_header(id: EltId, scroll: &UIScrollView) {
    let header = TREES.with(|trees| {
        let trees = trees.borrow();
        let state = trees.get(&id)?;
        if !state.header {
            return None;
        }
        state.header_view.clone()
    });
    if let Some(header) = header {
        let mut frame = header.frame();
        let y = scroll.contentOffset().y;
        if (frame.origin.y - y).abs() > 0.01 {
            frame.origin.y = y;
            header.setFrame(frame);
        }
    }
}

fn update_tree_selection(id: EltId) {
    let data = TREES.with(|trees| {
        let trees = trees.borrow();
        let state = trees.get(&id)?;
        Some((
            state.row_views.clone(),
            state.selected_nodes.clone(),
            state.no_selection,
            state.show_grid,
            state.bg,
        ))
    });
    let Some((row_views, selected_nodes, no_selection, show_grid, bg)) = data else {
        return;
    };
    for (index, row_view) in row_views.iter().enumerate() {
        let selected = !no_selection && selected_nodes.contains(&index);
        if selected {
            row_view.setBackgroundColor(Some(&UIColor::secondarySystemFillColor()));
        } else if let Some(bg) = bg {
            row_view.setBackgroundColor(Some(&support::ui_color(bg)));
        } else if show_grid && index % 2 == 1 {
            row_view.setBackgroundColor(Some(&UIColor::systemGray6Color()));
        } else {
            row_view.setBackgroundColor(None);
        }
    }
}

pub(super) fn create(backend: &mut IosBackend, id: EltId, parent: &UIView) -> Retained<UIView> {
    TREES.with(|trees| {
        trees.borrow_mut().insert(id, TreeState::new());
    });
    let mtm = backend.mtm();
    let scroll = UIScrollView::initWithFrame(
        mtm.alloc::<UIScrollView>(),
        CGRect::new(CGPoint::ZERO, CGSize::ZERO),
    );
    let scroll_view: &UIScrollView = &scroll;
    scroll_view
        .setContentInsetAdjustmentBehavior(UIScrollViewContentInsetAdjustmentBehavior::Never);
    scroll_view.setShowsVerticalScrollIndicator(true);
    scroll_view.setShowsHorizontalScrollIndicator(false);
    scroll_view.setAlwaysBounceVertical(true);
    scroll_view.setBackgroundColor(Some(&UIColor::systemBackgroundColor()));
    scroll_view.setAutoresizingMask(UIViewAutoresizing::None);

    let document = UIView::initWithFrame(
        mtm.alloc::<UIView>(),
        CGRect::new(CGPoint::ZERO, CGSize::ZERO),
    );
    document.setBackgroundColor(Some(&UIColor::systemBackgroundColor()));
    scroll_view.addSubview(&document);
    let header = UIView::initWithFrame(
        mtm.alloc::<UIView>(),
        CGRect::new(CGPoint::ZERO, CGSize::new(0.0, HEADER_HEIGHT)),
    );
    header.setClipsToBounds(true);
    document.addSubview(&header);
    TREES.with(|trees| {
        if let Some(state) = trees.borrow_mut().get_mut(&id) {
            state.document = Some(document);
            state.header_view = Some(header);
        }
    });

    let target = TreeTarget::new(mtm, backend as *mut IosBackend, id);
    // SAFETY: `target` is retained by the backend for the widget's lifetime
    // and implements the delegate protocol on the main thread; UIKit's
    // delegate property is weak.
    unsafe {
        scroll_view.setDelegate(Some(ProtocolObject::from_ref(&*target)));
    }
    let target_object = &target;
    // SAFETY: each recognizer is retained by the scroll view and targets
    // `target`, which the backend retains for the widget's lifetime.
    let single = unsafe {
        UITapGestureRecognizer::initWithTarget_action(
            mtm.alloc::<UITapGestureRecognizer>(),
            Some(target_object),
            Some(sel!(rowTapped:)),
        )
    };
    single.setNumberOfTapsRequired(1);
    single.setCancelsTouchesInView(false);
    single.setDelegate(Some(ProtocolObject::from_ref(&*target)));
    let double = unsafe {
        UITapGestureRecognizer::initWithTarget_action(
            mtm.alloc::<UITapGestureRecognizer>(),
            Some(target_object),
            Some(sel!(rowDoubleTapped:)),
        )
    };
    double.setNumberOfTapsRequired(2);
    double.setCancelsTouchesInView(false);
    double.setDelegate(Some(ProtocolObject::from_ref(&*target)));
    single.requireGestureRecognizerToFail(&double);
    let long_press = unsafe {
        UILongPressGestureRecognizer::initWithTarget_action(
            mtm.alloc::<UILongPressGestureRecognizer>(),
            Some(target_object),
            Some(sel!(rowLongPressed:)),
        )
    };
    long_press.setMinimumPressDuration(0.5);
    long_press.setCancelsTouchesInView(false);
    long_press.setDelegate(Some(ProtocolObject::from_ref(&*target)));
    scroll_view.addGestureRecognizer(&single);
    scroll_view.addGestureRecognizer(&double);
    scroll_view.addGestureRecognizer(&long_press);
    super::register_gesture_recognizer(&single);
    super::register_gesture_recognizer(&double);
    super::register_gesture_recognizer(&long_press);
    backend.retain_target(id, target);

    parent.addSubview(&scroll);
    Retained::into_super(scroll)
}

pub(super) fn apply(
    backend: &mut IosBackend,
    id: EltId,
    view: &UIView,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    let Some(scroll) = view.downcast_ref::<UIScrollView>() else {
        return false;
    };
    match (prop, value) {
        (PropKind::Geometry, PropValue::Rect(rect)) => {
            view.setFrame(support::ui_rect(*rect));
            layout_tree(backend, id, scroll);
            true
        }
        // `<Column name="…" weight="…"/>` children: a name and a share of the
        // width. Without columns a row still gets one blank column per cell.
        (PropKind::Tabs, PropValue::Rows(columns)) => {
            let specs = parse_columns(columns);
            with_state(id, |state| {
                state.columns = specs;
                state.column_count = state.columns.len().max(state.widest);
            });
            layout_tree(backend, id, scroll);
            true
        }
        // Each row is `[depth, cell0, cell1, …]`; the depth cell is not text.
        (PropKind::Rows, PropValue::Rows(rows)) => {
            let selected_top_rows: Vec<usize> = {
                let mut rows: Vec<usize> = with_state(id, |state| {
                    state
                        .selected_nodes
                        .iter()
                        .filter_map(|&index| state.nodes.get(index).map(|node| node.top))
                        .collect()
                });
                rows.sort_unstable();
                rows.dedup();
                rows
            };
            let (nodes, roots, widest) = build_nodes(rows);
            with_state(id, |state| {
                state.nodes = nodes;
                state.roots = roots;
                state.widest = widest;
                state.column_count = state.columns.len().max(widest);
                state.selected_nodes = selected_top_rows
                    .into_iter()
                    .filter_map(|row| state.roots.get(row).copied())
                    .collect();
            });
            layout_tree(backend, id, scroll);
            true
        }
        // The model speaks in top-level rows; the visible outline selects the
        // root node of each named row.
        (PropKind::Selection, PropValue::Selection(rows)) => {
            let previous = backend.suppress_echo;
            backend.suppress_echo = true;
            with_state(id, |state| {
                let mut selected = Vec::new();
                for &row in rows {
                    if let Some(&root) = state.roots.get(row) {
                        selected.push(root);
                    }
                }
                selected.sort_unstable();
                selected.dedup();
                state.selected_nodes = selected;
            });
            update_tree_selection(id);
            backend.suppress_echo = previous;
            true
        }
        (PropKind::Header, PropValue::Bool(show)) => {
            with_state(id, |state| state.header = *show);
            layout_tree(backend, id, scroll);
            true
        }
        // A QTreeView has no grid API. Alternating row colours are the closest
        // native visual that `showgrid` can toggle, matching AppKit/Qt.
        (PropKind::ShowGrid, PropValue::Bool(show)) => {
            with_state(id, |state| state.show_grid = *show);
            layout_tree(backend, id, scroll);
            true
        }
        (PropKind::RowHeight, PropValue::Int(height)) => {
            let height = (*height).clamp(0, i32::MAX as i64) as f64;
            with_state(id, |state| state.row_height = height);
            layout_tree(backend, id, scroll);
            true
        }
        (PropKind::FgColor, PropValue::Color(color)) => {
            with_state(id, |state| {
                state.fg = (*color != Color::Inherit).then_some(*color);
            });
            layout_tree(backend, id, scroll);
            true
        }
        (PropKind::BgColor, PropValue::Color(color)) => {
            with_state(id, |state| {
                state.bg = (*color != Color::Inherit).then_some(*color);
            });
            layout_tree(backend, id, scroll);
            true
        }
        (PropKind::NoSelection, PropValue::Bool(no_selection)) => {
            with_state(id, |state| state.no_selection = *no_selection);
            let previous = backend.suppress_echo;
            backend.suppress_echo = true;
            update_tree_selection(id);
            backend.suppress_echo = previous;
            true
        }
        (PropKind::ScrollBar, PropValue::Bool(show)) => {
            with_state(id, |state| state.scrollbar = *show);
            scroll.setShowsVerticalScrollIndicator(*show);
            true
        }
        _ => false,
    }
}

pub(super) fn query(
    _backend: &IosBackend,
    _id: EltId,
    _view: &UIView,
    what: QueryKind,
) -> Option<(i32, i32)> {
    Some(match what {
        QueryKind::SizeHint => (200, 150),
        QueryKind::MinSizeHint => (80, 60),
    })
}

/// Re-run the tree's column/document layout after a parent directly changed its
/// frame (for example a splitter pane resize), without a `setFrame:` callback.
pub(super) fn layout_if_tree(backend: &IosBackend, id: EltId, view: &UIView) {
    if let Some(scroll) = view.downcast_ref::<UIScrollView>() {
        layout_tree(backend, id, scroll);
    }
}

pub(super) fn forget(id: EltId) {
    TREES.with(|trees| {
        let state = trees.borrow_mut().remove(&id);
        if let Some(state) = state {
            for row_view in &state.row_views {
                row_view.removeFromSuperview();
                super::super::retire_native_object(row_view.clone());
            }
            if let Some(header) = &state.header_view {
                header.removeFromSuperview();
            }
        }
    });
}

pub(super) fn clear() {
    TREES.with(|trees| {
        trees.borrow_mut().clear();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_rows_map_to_their_top_level_root() {
        let rows = vec![
            vec!["0".into(), "Root".into(), "1".into()],
            vec!["1".into(), "Child".into(), "2".into()],
            vec!["2".into(), "Grandchild".into(), "3".into()],
            vec!["1".into(), "Sibling".into(), "4".into()],
            vec!["0".into(), "Other root".into(), "5".into()],
        ];
        let (nodes, roots, widest) = build_nodes(&rows);
        assert_eq!(roots.len(), 2);
        assert_eq!(widest, 2);
        assert_eq!(
            nodes.iter().map(|node| node.top).collect::<Vec<_>>(),
            vec![0, 0, 0, 0, 1]
        );
        assert_eq!(
            nodes.iter().map(|node| node.depth).collect::<Vec<_>>(),
            vec![0, 1, 2, 1, 0]
        );
    }

    #[test]
    fn depth_gaps_are_clamped_to_existing_parents() {
        let rows = vec![vec!["2".into(), "A".into()], vec!["9".into(), "B".into()]];
        let (nodes, roots, _) = build_nodes(&rows);
        assert_eq!(roots.len(), 1);
        assert_eq!(nodes[0].depth, 0);
        assert_eq!(nodes[1].depth, 1);
        assert_eq!(nodes[1].top, 0);
    }

    #[test]
    fn weighted_columns_keep_a_floor() {
        let specs = parse_columns(&[
            vec!["Name".into(), "2".into()],
            vec!["Value".into(), "1".into()],
        ]);
        let widths = column_widths(&specs, 2, 300.0);
        assert_eq!(widths.len(), 2);
        assert!(widths[0] > widths[1]);
        assert!(widths.iter().all(|width| *width >= 24.0));
    }
}
