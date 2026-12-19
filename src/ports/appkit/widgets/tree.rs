//! `<Tree>` — an `NSScrollView` around a view-based `NSOutlineView`.
//!
//! Rows arrive as `[depth, cell0, cell1, …]`: the first cell is the nesting
//! level, the rest are the visible columns. They are rebuilt into a small
//! arena whose node index doubles as the outline view's item object (`NSNumber`
//! gives the outline view a stable identity for each node). Columns arrive
//! under `Tabs` as `[name, weight, …]`, the same message the Qt5 tree uses.
//!
//! A user selection is mapped back to the top-level row that owns the selected
//! item, exactly like Qt's `tree_top_level_row`, because the model above only
//! knows top-level row indexes. Clicks are reported straight from
//! `mouseDown:`/`rightMouseDown:` overrides; keyboard selection changes travel
//! through `outlineViewSelectionDidChange:`.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use super::super::{support, AppKitBackend};
use crate::tree::{EltId, Event};
use crate::types::{PropKind, PropValue};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSBorderType, NSControlTextEditingDelegate, NSEvent, NSOutlineView,
    NSOutlineViewDataSource, NSOutlineViewDelegate, NSScrollView, NSTableCellView, NSTableColumn,
    NSTableColumnResizingOptions, NSTableHeaderView, NSTableViewColumnAutoresizingStyle,
    NSTableViewGridLineStyle, NSTableViewSelectionHighlightStyle, NSTextField, NSView,
};
use objc2_foundation::{
    NSNotFound, NSNotification, NSNumber, NSObjectProtocol, NSPoint, NSRect, NSSize,
};

/// One column as declared by `<Column name="…" weight="…"/>`.
#[derive(Clone)]
struct ColumnSpec {
    name: String,
    weight: f64,
}

/// One row of the model tree. `item` is the `NSNumber` handed to the outline
/// view; keeping it here gives every node a stable object identity.
struct Node {
    cells: Vec<String>,
    children: Vec<usize>,
    /// Zero-based top-level root this node hangs from.
    top: usize,
    item: Retained<AnyObject>,
}

struct TreeState {
    nodes: Vec<Node>,
    roots: Vec<usize>,
    columns: Vec<ColumnSpec>,
    /// Widest row seen, in cells after the depth cell.
    widest: usize,
    column_count: usize,
    no_selection: bool,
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
        }
    }
}

thread_local! {
    /// The model of each live tree. An arena slot can be reused after its node
    /// is destroyed, so `create` starts the entry empty; destroyed widgets
    /// leave an inert entry behind, for there is no destroy hook in the
    /// contract.
    static TREES: RefCell<HashMap<EltId, TreeState>> = RefCell::new(HashMap::new());
}

struct TreeIvars {
    backend: Cell<usize>,
    id: EltId,
}

impl TreeIvars {
    fn new(backend: *mut AppKitBackend, id: EltId) -> Self {
        Self {
            backend: Cell::new(backend as usize),
            id,
        }
    }

    fn with(&self, f: impl FnOnce(&mut AppKitBackend, EltId)) {
        let backend = self.backend.get();
        if backend == 0 {
            return;
        }
        f(unsafe { &mut *(backend as *mut AppKitBackend) }, self.id);
    }
}

define_class!(
    /// The outline view itself: data source, delegate and click handling.
    // SAFETY: the AppKit protocols require main-thread-only use, which the
    // class declares. It only keeps the backend address and its element id;
    // the model lives in the side table.
    #[unsafe(super(NSOutlineView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = TreeIvars]
    struct TreeOutlineView;

    impl TreeOutlineView {
        #[unsafe(method(outlineView:numberOfChildrenOfItem:))]
        fn number_of_children(&self, _outline_view: &NSOutlineView, item: Option<&AnyObject>) -> isize {
            let id = self.ivars().id;
            TREES.with(|trees| {
                let trees = trees.borrow();
                let Some(state) = trees.get(&id) else {
                    return 0;
                };
                match item.and_then(node_index) {
                    None => state.roots.len() as isize,
                    Some(index) => state
                        .nodes
                        .get(index)
                        .map_or(0, |node| node.children.len() as isize),
                }
            })
        }

        #[unsafe(method_id(outlineView:child:ofItem:))]
        fn child_of_item(
            &self,
            _outline_view: &NSOutlineView,
            index: isize,
            item: Option<&AnyObject>,
        ) -> Retained<AnyObject> {
            let id = self.ivars().id;
            TREES.with(|trees| {
                let trees = trees.borrow();
                let Some(state) = trees.get(&id) else {
                    return empty_item();
                };
                let Some(index) = usize::try_from(index).ok() else {
                    return empty_item();
                };
                let node_index = match item.and_then(node_index) {
                    None => state.roots.get(index).copied(),
                    Some(parent) => state
                        .nodes
                        .get(parent)
                        .and_then(|node| node.children.get(index).copied()),
                };
                // Only reachable if the outline view still asks about an item
                // from a model that has just been replaced.
                node_index
                    .and_then(|node| state.nodes.get(node))
                    .map_or_else(empty_item, |node| node.item.clone())
            })
        }

        #[unsafe(method(outlineView:isItemExpandable:))]
        fn is_item_expandable(&self, _outline_view: &NSOutlineView, item: &AnyObject) -> bool {
            let id = self.ivars().id;
            let Some(index) = node_index(item) else {
                return false.into();
            };
            TREES
                .with(|trees| {
                    trees
                        .borrow()
                        .get(&id)
                        .and_then(|state| state.nodes.get(index))
                        .is_some_and(|node| !node.children.is_empty())
                })
                .into()
        }

        #[unsafe(method_id(outlineView:viewForTableColumn:item:))]
        fn view_for_table_column(
            &self,
            outline_view: &NSOutlineView,
            table_column: Option<&NSTableColumn>,
            item: &AnyObject,
        ) -> Option<Retained<NSView>> {
            (|| {
                let id = self.ivars().id;
                let column = table_column.and_then(column_index)?;
                let index = node_index(item)?;
                let text = TREES.with(|trees| {
                    trees
                        .borrow()
                        .get(&id)
                        .and_then(|state| state.nodes.get(index))
                        .and_then(|node| node.cells.get(column).cloned())
                        .unwrap_or_default()
                });

                let mtm = MainThreadMarker::new()?;
                let width = table_column.map_or(120.0, |column| column.width());
                let height = outline_view.rowHeight().max(1.0);
                let cell = NSTableCellView::initWithFrame(
                    mtm.alloc(),
                    NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, height)),
                );
                let label = NSTextField::labelWithString(&support::ns_string(&text), mtm);
                label.setFrame(NSRect::new(
                    NSPoint::new(2.0, 1.0),
                    NSSize::new((width - 4.0).max(0.0), (height - 2.0).max(0.0)),
                ));
                label.setAutoresizingMask(
                    NSAutoresizingMaskOptions::ViewWidthSizable
                        | NSAutoresizingMaskOptions::ViewHeightSizable,
                );
                label.setLineBreakMode(objc2_app_kit::NSLineBreakMode::ByTruncatingTail);
                cell.addSubview(&label);
                unsafe { cell.setTextField(Some(&label)) };
                Some(Retained::into_super(cell))
            })()
        }

        #[unsafe(method(outlineViewSelectionDidChange:))]
        fn selection_did_change(&self, _notification: &NSNotification) {
            let id = self.ivars().id;
            let selected = self.selectedRowIndexes();
            let rows = TREES.with(|trees| {
                let trees = trees.borrow();
                let Some(state) = trees.get(&id) else {
                    return Vec::new();
                };
                let not_found = NSNotFound as usize;
                let mut rows = Vec::new();
                let mut row = selected.firstIndex();
                while row != not_found {
                    if let Some(item) = self.itemAtRow(row as isize) {
                        if let Some(index) = node_index(&item) {
                            if let Some(node) = state.nodes.get(index) {
                                if !rows.contains(&node.top) {
                                    rows.push(node.top);
                                }
                            }
                        }
                    }
                    row = selected.indexGreaterThanIndex(row);
                }
                rows.sort_unstable();
                rows
            });
            self.ivars().with(|backend, id| {
                if backend.is_echoing() {
                    return;
                }
                backend.fire_event(id, Event::SelectionChanged(rows));
            });
        }

        #[unsafe(method(outlineView:shouldSelectItem:))]
        fn should_select_item(&self, _outline_view: &NSOutlineView, _item: &AnyObject) -> bool {
            let id = self.ivars().id;
            TREES
                .with(|trees| {
                    !trees
                        .borrow()
                        .get(&id)
                        .is_some_and(|state| state.no_selection)
                })
                .into()
        }

        #[unsafe(method(outlineView:didClickTableColumn:))]
        fn did_click_table_column(&self, _outline_view: &NSOutlineView, column: &NSTableColumn) {
            let Some(index) = column_index(column) else {
                return;
            };
            self.ivars().with(|backend, id| {
                if backend.is_echoing() {
                    return;
                }
                backend.fire_event(id, Event::HeaderClicked(index));
            });
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            let row = self.row_at_event(event);
            let _: () = unsafe { msg_send![super(self), mouseDown: event] };
            if event.clickCount() >= 2 {
                self.fire_row_event(row, Event::RowDoubleClicked);
            } else {
                self.fire_row_event(row, Event::RowClicked);
            }
        }

        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, event: &NSEvent) {
            let point = self.convertPoint_fromView(event.locationInWindow(), None);
            let top = self.top_row(self.rowAtPoint(point));
            let _: () = unsafe { msg_send![super(self), rightMouseDown: event] };
            let id = self.ivars().id;
            self.ivars().with(|backend, _| {
                if backend.is_echoing() {
                    return;
                }
                backend.fire_event(
                    id,
                    Event::ContextMenuRequest {
                        row: top,
                        x: Some(point.x.round() as i32),
                        y: Some(point.y.round() as i32),
                    },
                );
            });
        }
    }

    unsafe impl NSObjectProtocol for TreeOutlineView {}
    unsafe impl NSControlTextEditingDelegate for TreeOutlineView {}
    unsafe impl NSOutlineViewDataSource for TreeOutlineView {}
    unsafe impl NSOutlineViewDelegate for TreeOutlineView {}
);

impl TreeOutlineView {
    fn new(mtm: MainThreadMarker, backend: *mut AppKitBackend, id: EltId) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(TreeIvars::new(backend, id));
        unsafe {
            msg_send![
                super(this),
                initWithFrame: NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(240.0, 100.0))
            ]
        }
    }

    fn row_at_event(&self, event: &NSEvent) -> isize {
        let point = self.convertPoint_fromView(event.locationInWindow(), None);
        self.rowAtPoint(point)
    }

    /// Turn a visible row into the top-level row it belongs to.
    fn top_row(&self, row: isize) -> Option<usize> {
        if row < 0 {
            return None;
        }
        let item = self.itemAtRow(row)?;
        let index = node_index(&item)?;
        let id = self.ivars().id;
        TREES.with(|trees| {
            trees
                .borrow()
                .get(&id)
                .and_then(|state| state.nodes.get(index))
                .map(|node| node.top)
        })
    }

    fn fire_row_event(&self, row: isize, make: fn(usize) -> Event) {
        let Some(top) = self.top_row(row) else {
            return;
        };
        self.ivars().with(|backend, id| {
            if backend.is_echoing() {
                return;
            }
            backend.fire_event(id, make(top));
        });
    }
}

/// The node index carried by one of our `NSNumber` item objects.
fn node_index(item: &AnyObject) -> Option<usize> {
    let number = item.downcast_ref::<NSNumber>()?;
    usize::try_from(number.integerValue()).ok()
}

/// The index encoded in a column identifier.
fn column_index(column: &NSTableColumn) -> Option<usize> {
    column.identifier().to_string().parse().ok()
}

/// A never-used item for the (unreachable) case where the outline view asks
/// about a node that has just been replaced.
fn empty_item() -> Retained<AnyObject> {
    let number = NSNumber::numberWithInteger(-1);
    unsafe { Retained::cast_unchecked(number) }
}

pub(super) fn create(backend: &mut AppKitBackend, id: EltId, parent: &NSView) -> Retained<NSView> {
    TREES.with(|trees| {
        trees.borrow_mut().insert(id, TreeState::new());
    });

    let mtm = backend.mtm();
    let scroll = NSScrollView::initWithFrame(
        mtm.alloc(),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(240.0, 100.0)),
    );
    scroll.setHasVerticalScroller(true);
    scroll.setHasHorizontalScroller(false);
    scroll.setBorderType(NSBorderType::BezelBorder);
    scroll.setDrawsBackground(true);
    scroll.setAutohidesScrollers(true);

    let outline = TreeOutlineView::new(mtm, backend as *mut AppKitBackend, id);
    outline.setAllowsMultipleSelection(true);
    outline.setAllowsEmptySelection(true);
    outline.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
    outline.setAutoresizesOutlineColumn(false);
    outline.setIndentationPerLevel(16.0);
    outline.setColumnAutoresizingStyle(NSTableViewColumnAutoresizingStyle::NoColumnAutoresizing);
    outline.setSelectionHighlightStyle(NSTableViewSelectionHighlightStyle::Regular);
    outline.setGridStyleMask(NSTableViewGridLineStyle::GridNone);
    outline.setIntercellSpacing(NSSize::new(3.0, 2.0));
    unsafe {
        outline.setDataSource(Some(ProtocolObject::from_ref(&*outline)));
        outline.setDelegate(Some(ProtocolObject::from_ref(&*outline)));
    }

    scroll.setDocumentView(Some(&outline));
    parent.addSubview(&scroll);
    Retained::into_super(scroll)
}

pub(super) fn apply(
    backend: &mut AppKitBackend,
    id: EltId,
    view: &NSView,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    let Some(scroll) = view.downcast_ref::<NSScrollView>() else {
        return false;
    };
    let Some(document) = scroll.documentView() else {
        return false;
    };
    let Some(outline) = document.downcast_ref::<NSOutlineView>() else {
        return false;
    };
    let mtm = backend.mtm();

    match (prop, value) {
        // `<Column name="…" weight="…"/>` children: a name and a share of the
        // width. Without columns a row still gets one blank column per cell.
        (PropKind::Tabs, PropValue::Rows(columns)) => {
            let specs = parse_columns(columns);
            let (specs, count) = TREES.with(|trees| {
                let mut trees = trees.borrow_mut();
                let Some(state) = trees.get_mut(&id) else {
                    return (specs, 0);
                };
                state.columns = specs;
                state.column_count = state.columns.len().max(state.widest);
                (state.columns.clone(), state.column_count)
            });
            rebuild_columns(outline, &specs, count, mtm, column_width(outline));
            true
        }
        // Each row is `[depth, cell0, cell1, …]`; the depth cell is not text.
        (PropKind::Rows, PropValue::Rows(rows)) => {
            let (nodes, roots, widest) = build_nodes(rows);
            let (specs, count) = TREES.with(|trees| {
                let mut trees = trees.borrow_mut();
                let Some(state) = trees.get_mut(&id) else {
                    return (Vec::new(), 0);
                };
                state.nodes = nodes;
                state.roots = roots;
                state.widest = widest;
                state.column_count = state.columns.len().max(widest);
                (state.columns.clone(), state.column_count)
            });
            if outline.numberOfColumns() != count as isize {
                rebuild_columns(outline, &specs, count, mtm, column_width(outline));
            }

            let roots: Vec<Retained<AnyObject>> = TREES.with(|trees| {
                let trees = trees.borrow();
                trees
                    .get(&id)
                    .map(|state| {
                        state
                            .roots
                            .iter()
                            .filter_map(|&root| state.nodes.get(root))
                            .map(|node| node.item.clone())
                            .collect()
                    })
                    .unwrap_or_default()
            });

            let was_suppressed = backend.suppress_echo;
            backend.suppress_echo = true;
            outline.reloadData();
            // Qt expands every parent while the hierarchy is built, so the
            // first picture of the tree is fully open.
            for root in &roots {
                unsafe { outline.expandItem_expandChildren(Some(&**root), true) };
            }
            backend.suppress_echo = was_suppressed;
            true
        }
        // The model speaks in top-level rows; the outline view in visible rows.
        (PropKind::Selection, PropValue::Selection(rows)) => {
            let indexes = TREES.with(|trees| {
                let trees = trees.borrow();
                let Some(state) = trees.get(&id) else {
                    return Vec::new();
                };
                let mut indexes = Vec::new();
                for &row in rows {
                    let Some(node) = state.roots.get(row).and_then(|&root| state.nodes.get(root))
                    else {
                        continue;
                    };
                    let index = unsafe { outline.rowForItem(Some(&*node.item)) };
                    if index >= 0 {
                        indexes.push(index as usize);
                    }
                }
                indexes
            });
            let was_suppressed = backend.suppress_echo;
            backend.suppress_echo = true;
            let set = objc2_foundation::NSMutableIndexSet::indexSet();
            for index in indexes {
                set.addIndex(index);
            }
            outline.selectRowIndexes_byExtendingSelection(&set, false);
            backend.suppress_echo = was_suppressed;
            true
        }
        (PropKind::Header, PropValue::Bool(show)) => {
            if *show {
                if outline.headerView().is_none() {
                    let header = NSTableHeaderView::initWithFrame(
                        mtm.alloc(),
                        NSRect::new(
                            NSPoint::new(0.0, 0.0),
                            NSSize::new(column_width(outline), 23.0),
                        ),
                    );
                    outline.setHeaderView(Some(&header));
                }
            } else {
                outline.setHeaderView(None);
            }
            true
        }
        // A QTreeView has no grid API. Alternating row colours are the closest
        // native, non-CSS visual that `showgrid` can sensibly toggle.
        (PropKind::ShowGrid, PropValue::Bool(show)) => {
            outline.setUsesAlternatingRowBackgroundColors(*show);
            true
        }
        (PropKind::RowHeight, PropValue::Int(height)) => {
            outline.setRowHeight((*height).clamp(0, i32::MAX as i64) as f64);
            true
        }
        (PropKind::NoSelection, PropValue::Bool(no_selection)) => {
            TREES.with(|trees| {
                if let Some(state) = trees.borrow_mut().get_mut(&id) {
                    state.no_selection = *no_selection;
                }
            });
            outline.setSelectionHighlightStyle(if *no_selection {
                NSTableViewSelectionHighlightStyle::None
            } else {
                NSTableViewSelectionHighlightStyle::Regular
            });
            true
        }
        // The generic handler still owns the scroll view's frame; this only
        // re-shares the width between the weighted columns.
        (PropKind::Geometry, PropValue::Rect(rect)) => {
            let (specs, count) = TREES.with(|trees| {
                let trees = trees.borrow();
                let Some(state) = trees.get(&id) else {
                    return (Vec::new(), 0);
                };
                (state.columns.clone(), state.column_count)
            });
            fit_columns(outline, &specs, count, rect.width.max(0) as f64);
            false
        }
        _ => false,
    }
}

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

        let (parent, top) = if depth == 0 {
            (None, next_top)
        } else {
            (Some(stack[depth - 1]), tops[depth - 1])
        };
        let index = nodes.len();
        let number = NSNumber::numberWithInteger(index as isize);
        nodes.push(Node {
            cells,
            children: Vec::new(),
            top,
            item: unsafe { Retained::cast_unchecked(number) },
        });
        match parent {
            Some(parent) => nodes[parent].children.push(index),
            None => roots.push(index),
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

fn column_width(outline: &NSOutlineView) -> f64 {
    let width = outline.bounds().size.width;
    if width > 0.0 {
        width
    } else {
        240.0
    }
}

/// Recreate the table columns after a change to the declared ones or to the
/// number of cells in a row.
fn rebuild_columns(
    outline: &NSOutlineView,
    specs: &[ColumnSpec],
    count: usize,
    mtm: MainThreadMarker,
    available: f64,
) {
    let existing = outline.tableColumns();
    for column in existing.iter() {
        outline.removeTableColumn(&column);
    }

    let widths = column_widths(specs, count, available);
    for (index, width) in widths.into_iter().enumerate() {
        let identifier = support::ns_string(&index.to_string());
        let column = NSTableColumn::initWithIdentifier(mtm.alloc(), &identifier);
        let name = specs.get(index).map_or("", |spec| spec.name.as_str());
        column.setTitle(&support::ns_string(name));
        column.setResizingMask(NSTableColumnResizingOptions::UserResizingMask);
        column.setMinWidth(24.0);
        column.setWidth(width);
        outline.addTableColumn(&column);
        if index == 0 {
            unsafe { outline.setOutlineTableColumn(Some(&column)) };
        }
    }
    fit_columns(outline, specs, count, available);
}

fn fit_columns(outline: &NSOutlineView, specs: &[ColumnSpec], count: usize, available: f64) {
    let widths = column_widths(specs, count, available);
    let columns = outline.tableColumns();
    for (column, width) in columns.iter().zip(widths) {
        column.setWidth(width);
    }
}

fn column_widths(specs: &[ColumnSpec], count: usize, available: f64) -> Vec<f64> {
    if count == 0 {
        return Vec::new();
    }
    let weights: Vec<f64> = (0..count)
        .map(|index| specs.get(index).map_or(1.0, |spec| spec.weight))
        .collect();
    let total: f64 = weights.iter().sum();
    // Every column keeps a small floor; the intercell spacing is part of the
    // table's own geometry, so leave a couple of points per column for it.
    let usable = (available - 3.0 * count as f64).max(count as f64 * 24.0);
    weights
        .into_iter()
        .map(|weight| (usable * weight / total).max(24.0))
        .collect()
}
