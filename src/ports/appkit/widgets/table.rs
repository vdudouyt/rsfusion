//! `<Table>` — an `NSScrollView` around a view-based `NSTableView`.
//!
//! Columns arrive under `Tabs`/`Rows` as `[name, weight, width?, align?]`
//! rows, rows under `Rows` as plain strings. The table is its own data source
//! and delegate, so one object builds the labels and reports clicks.
//!
//! Sizing is the one part AppKit does not do for us: a table's columns are a
//! share of the viewport width, which changes on every layout even though the
//! column declarations do not. The specs are therefore kept beside the native
//! view (there is nowhere on an `NSTableColumn` to remember a weight), and the
//! widths are recomputed when the scroll view's frame moves or a refill is
//! processed. The last fitted `(width, specs)` pair skips the no-op resize the
//! layout sends on every pass.
//!
//! Native widgets in cells (`SetCell`) are ordinary views moved into the table
//! as subviews, one per cell, and positioned from `frameOfCellAtColumn:row:`.
//! They scroll with the document because the table is the scroll view's
//! document view, and they are detached when their table is destroyed or
//! refilled away.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use super::super::{support, AppKitBackend};
use crate::tree::{EltId, Event};
use crate::types::{PropKind, PropValue, QueryKind};

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSBorderType, NSControlTextEditingDelegate, NSEvent,
    NSLineBreakMode, NSScrollView, NSTableColumn, NSTableColumnResizingOptions, NSTableHeaderView,
    NSTableView, NSTableViewColumnAutoresizingStyle, NSTableViewDataSource, NSTableViewDelegate,
    NSTableViewGridLineStyle, NSTextAlignment, NSTextField, NSView, NSWindowOrderingMode,
};
use objc2_foundation::{
    NSMutableIndexSet, NSNotification, NSObjectProtocol, NSPoint, NSRect, NSSize,
};

/// One column's declaration. Kept here because a native column only stores its
/// resulting width and title; the weight has to survive until the next refit.
#[derive(Clone, PartialEq, Eq)]
struct ColumnSpec {
    title: String,
    weight: i32,
    /// A fixed width in points, or 0 for "take a share of the leftovers".
    width: i32,
    align: NSTextAlignment,
}

/// Everything about a table that is not already in the native view.
struct TableState {
    rows: Vec<Vec<String>>,
    columns: Vec<ColumnSpec>,
    /// The viewport width and specs the columns were last divided for.
    refit: Option<(i32, Vec<ColumnSpec>)>,
    /// The rows the program last asked for, kept so a refill can restore them.
    selection: Vec<usize>,
    row_height: f64,
    word_wrap: bool,
    show_grid: bool,
    header: bool,
    no_selection: bool,
    /// Native widgets placed in cells, keyed by `(row, column)`.
    cells: HashMap<(usize, usize), EltId>,
}

impl Default for TableState {
    fn default() -> Self {
        Self {
            rows: Vec::new(),
            columns: Vec::new(),
            refit: None,
            selection: Vec::new(),
            // Qt's QTableView starts at a style-dependent height; 24 leaves
            // room for the labels and the small widgets demos put in cells.
            row_height: 24.0,
            word_wrap: true,
            show_grid: true,
            header: true,
            no_selection: false,
            cells: HashMap::new(),
        }
    }
}

thread_local! {
    /// One entry per live table. An arena slot can be reused after its node is
    /// destroyed, so `create` starts the entry fresh; destroyed widgets remove
    /// theirs in the backend's destroy hook.
    static TABLES: RefCell<HashMap<EltId, TableState>> = RefCell::new(HashMap::new());
}

fn with_state<R>(id: EltId, f: impl FnOnce(&mut TableState) -> R) -> R {
    TABLES.with(|tables| f(tables.borrow_mut().entry(id).or_default()))
}

/// Instance data of the table and its scroll view: the backend to re-enter and
/// the node whose rows/cells are being handled.
struct TableIvars {
    backend: Cell<usize>,
    id: EltId,
}

impl TableIvars {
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
    /// The table view: rows, labels, selection and clicks.
    // SAFETY: the protocols require main-thread-only use, which the class
    // declares; the ivars are an integer and an id, and there is no `Drop`.
    #[unsafe(super(NSTableView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = TableIvars]
    struct TableView;

    impl TableView {
        #[unsafe(method(numberOfRowsInTableView:))]
        fn number_of_rows(&self, _table_view: &NSTableView) -> isize {
            with_state(self.ivars().id, |state| state.rows.len() as isize)
        }

        #[unsafe(method_id(tableView:viewForTableColumn:row:))]
        fn view_for(
            &self,
            _table_view: &NSTableView,
            table_column: Option<&NSTableColumn>,
            row: isize,
        ) -> Option<Retained<NSView>> {
            (|| {
                let row = usize::try_from(row).ok()?;
                let column = column_index(table_column)?;
                let id = self.ivars().id;
                let (mut text, align, wrap, has_widget) = with_state(id, |state| {
                    let text = state
                        .rows
                        .get(row)
                        .and_then(|row| row.get(column))
                        .cloned()
                        .unwrap_or_default();
                    let align = state
                        .columns
                        .get(column)
                        .map_or(NSTextAlignment::Left, |spec| spec.align);
                    (
                        text,
                        align,
                        state.word_wrap,
                        state.cells.contains_key(&(row, column)),
                    )
                });
                // A native cell widget draws the cell; the label underneath must
                // not show its text around the widget's edges.
                if has_widget {
                    text.clear();
                }
                let mtm = MainThreadMarker::new().expect("table delegate runs on the main thread");
                let label = NSTextField::labelWithString(&support::ns_string(&text), mtm);
                label.setAlignment(align);
                label.setUsesSingleLineMode(!wrap);
                label.setLineBreakMode(if wrap {
                    NSLineBreakMode::ByWordWrapping
                } else {
                    NSLineBreakMode::ByTruncatingTail
                });
                label.setMaximumNumberOfLines(if wrap { 0 } else { 1 });
                Some(Retained::into_super(Retained::into_super(label)))
            })()
        }

        #[unsafe(method(tableViewSelectionDidChange:))]
        fn selection_changed(&self, _notification: &NSNotification) {
            let id = self.ivars().id;
            let row = self.selectedRow();
            // Clicking below the last row clears the selection; Qt reports
            // nothing for that, and so does this port.
            if row < 0 {
                return;
            }
            let rows = vec![row as usize];
            // A refill restores this, so remember what the user picked as well
            // as forwarding it.
            with_state(id, |state| state.selection = rows.clone());
            self.ivars().with(|backend, id| {
                if backend.is_echoing() {
                    return;
                }
                backend.fire_event(id, Event::SelectionChanged(rows));
            });
        }

        #[unsafe(method(tableView:shouldSelectRow:))]
        fn should_select_row(&self, _table_view: &NSTableView, _row: isize) -> bool {
            with_state(self.ivars().id, |state| !state.no_selection)
        }

        #[unsafe(method(tableView:didClickTableColumn:))]
        fn did_click_column(&self, _table_view: &NSTableView, table_column: &NSTableColumn) {
            let Some(column) = column_index(Some(table_column)) else {
                return;
            };
            let id = self.ivars().id;
            self.ivars()
                .with(|backend, _| backend.fire_event(id, Event::HeaderClicked(column)));
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            let row = self.row_at(event);
            if row >= 0 {
                let id = self.ivars().id;
                let double = event.clickCount() == 2;
                self.ivars().with(|backend, _| {
                    if backend.is_echoing() {
                        return;
                    }
                    backend.fire_event(id, Event::RowClicked(row as usize));
                    if double {
                        backend.fire_event(id, Event::RowDoubleClicked(row as usize));
                    }
                });
            }
            // The selection change this may make is reported by the delegate,
            // exactly like Qt's cellPressed followed by itemSelectionChanged.
            let _: () = unsafe { msg_send![super(self), mouseDown: event] };
        }

        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, event: &NSEvent) {
            let row = self.row_at(event);
            if row >= 0 {
                let id = self.ivars().id;
                self.ivars()
                    .with(|backend, _| backend.fire_event(id, Event::RowRightClicked(row as usize)));
            }
            let _: () = unsafe { msg_send![super(self), rightMouseDown: event] };
        }
    }

    unsafe impl NSObjectProtocol for TableView {}
    unsafe impl NSControlTextEditingDelegate for TableView {}
    unsafe impl NSTableViewDataSource for TableView {}
    unsafe impl NSTableViewDelegate for TableView {}
);

impl TableView {
    fn new(
        mtm: MainThreadMarker,
        backend: *mut AppKitBackend,
        id: EltId,
        frame: NSRect,
    ) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(TableIvars::new(backend, id));
        unsafe { msg_send![super(this), initWithFrame: frame] }
    }

    /// The row under the mouse, in table coordinates, or -1.
    fn row_at(&self, event: &NSEvent) -> isize {
        let point = self.convertPoint_fromView(event.locationInWindow(), None);
        self.rowAtPoint(point)
    }
}

define_class!(
    /// The scroll view: tells the table when the viewport width it divides has
    /// changed. The layout addresses the scroll view, not the document view, so
    /// this is the only frame callback guaranteed to see every geometry update.
    // SAFETY: NSScrollView is main-thread-only; the ivars are an integer and an
    // id, and there is no `Drop`.
    #[unsafe(super(NSScrollView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = TableIvars]
    struct TableScroll;

    impl TableScroll {
        #[unsafe(method(setFrame:))]
        fn set_frame(&self, frame: NSRect) {
            let _: () = unsafe { msg_send![super(self), setFrame: frame] };
            let backend = self.ivars().backend.get();
            if backend == 0 {
                return;
            }
            let backend = unsafe { &mut *(backend as *mut AppKitBackend) };
            let scroll: &NSScrollView = self;
            refit_columns(self.ivars().id, scroll);
            layout_cells(backend, self.ivars().id, scroll, false);
        }
    }

    unsafe impl NSObjectProtocol for TableScroll {}
);

impl TableScroll {
    fn new(
        mtm: MainThreadMarker,
        backend: *mut AppKitBackend,
        id: EltId,
        frame: NSRect,
    ) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(TableIvars::new(backend, id));
        unsafe { msg_send![super(this), initWithFrame: frame] }
    }
}

/// The column's index, parsed from the `cN` identifier the columns are created
/// with.
fn column_index(column: Option<&NSTableColumn>) -> Option<usize> {
    column?
        .identifier()
        .to_string()
        .strip_prefix('c')?
        .parse()
        .ok()
}

pub(super) fn query(
    _backend: &AppKitBackend,
    _id: EltId,
    _view: &NSView,
    what: QueryKind,
) -> Option<(i32, i32)> {
    Some(match what {
        // `QTableWidget`'s default size hint. It matters for views that do not
        // declare a window size: at 200 points the four-column demo elides
        // "Size" and "Open", which Qt does not.
        QueryKind::SizeHint => (256, 192),
        QueryKind::MinSizeHint => (80, 60),
    })
}

pub(super) fn create(backend: &mut AppKitBackend, id: EltId, parent: &NSView) -> Retained<NSView> {
    // An arena slot can be reused after its node is destroyed, so start every
    // new table from a clean state.
    TABLES.with(|tables| {
        tables.borrow_mut().insert(id, TableState::default());
    });

    let mtm = backend.mtm();
    let scroll = TableScroll::new(
        mtm,
        backend as *mut AppKitBackend,
        id,
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(240.0, 100.0)),
    );
    scroll.setHasVerticalScroller(true);
    scroll.setHasHorizontalScroller(false);
    scroll.setBorderType(NSBorderType::BezelBorder);
    scroll.setDrawsBackground(true);
    scroll.setAutohidesScrollers(true);

    let table = TableView::new(
        mtm,
        backend as *mut AppKitBackend,
        id,
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(240.0, 100.0)),
    );
    table.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
    table.setAllowsMultipleSelection(false);
    table.setAllowsEmptySelection(true);
    table.setUsesAlternatingRowBackgroundColors(false);
    table.setColumnAutoresizingStyle(NSTableViewColumnAutoresizingStyle::NoColumnAutoresizing);
    table.setRowHeight(24.0);
    table.setIntercellSpacing(NSSize::new(0.0, 0.0));
    // Qt's QTableView shows grid lines by default; AppKit starts with none.
    table.setGridStyleMask(
        NSTableViewGridLineStyle::SolidVerticalGridLineMask
            | NSTableViewGridLineStyle::SolidHorizontalGridLineMask,
    );
    // The default table comes with a header; keep it visible from the start.
    let header = NSTableHeaderView::initWithFrame(
        NSTableHeaderView::alloc(mtm),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(100.0, 24.0)),
    );
    table.setHeaderView(Some(&header));

    unsafe {
        table.setDataSource(Some(ProtocolObject::from_ref(&*table)));
        table.setDelegate(Some(ProtocolObject::from_ref(&*table)));
    }

    scroll.setDocumentView(Some(&table));
    parent.addSubview(&scroll);
    Retained::into_super(Retained::into_super(scroll))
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
    let Some(table) = document.downcast_ref::<NSTableView>() else {
        return false;
    };

    match (prop, value) {
        // A table's columns travel under the same message as a tab bar's
        // labels, but carry `[name, weight, width?, align?]` per column.
        (PropKind::Tabs, PropValue::Rows(columns)) => {
            let specs = parse_columns(columns);
            let was_suppressed = backend.suppress_echo;
            backend.suppress_echo = true;

            let existing = table.tableColumns();
            for i in (0..existing.count()).rev() {
                let column = existing.objectAtIndex(i);
                table.removeTableColumn(&column);
            }
            for (i, spec) in specs.iter().enumerate() {
                let column = NSTableColumn::initWithIdentifier(
                    backend.mtm().alloc(),
                    &support::ns_string(&format!("c{i}")),
                );
                column.setTitle(&support::ns_string(&spec.title));
                column.setResizingMask(NSTableColumnResizingOptions::UserResizingMask);
                // A placeholder; `refit_columns` gives it the real share.
                column.setWidth(80.0);
                table.addTableColumn(&column);
            }
            with_state(id, |state| {
                state.columns = specs;
                state.refit = None;
            });
            table.reloadData();
            let selection = with_state(id, |state| state.selection.clone());
            select_rows(table, id, &selection);
            backend.suppress_echo = was_suppressed;

            refit_columns(id, scroll);
            layout_cells(backend, id, scroll, true);
            true
        }
        (PropKind::Rows, PropValue::Rows(rows)) => {
            let resized = with_state(id, |state| {
                let resized = state.rows.len() != rows.len();
                state.rows = rows.clone();
                resized
            });
            let was_suppressed = backend.suppress_echo;
            backend.suppress_echo = true;
            table.reloadData();
            // Refilling drops the selection, which the program has not revoked.
            let selection = with_state(id, |state| state.selection.clone());
            select_rows(table, id, &selection);
            backend.suppress_echo = was_suppressed;

            refit_columns(id, scroll);
            layout_cells(backend, id, scroll, resized);
            true
        }
        (PropKind::Selection, PropValue::Selection(rows)) => {
            // Remembered as well as painted: the next refill drops what is
            // painted, and the model will not repeat itself over rows it has
            // already asked for.
            with_state(id, |state| state.selection = rows.clone());
            let was_suppressed = backend.suppress_echo;
            backend.suppress_echo = true;
            select_rows(table, id, rows);
            backend.suppress_echo = was_suppressed;
            true
        }
        (PropKind::Header, PropValue::Bool(show)) => {
            with_state(id, |state| state.header = *show);
            if *show {
                if table.headerView().is_none() {
                    let header = NSTableHeaderView::initWithFrame(
                        NSTableHeaderView::alloc(backend.mtm()),
                        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(100.0, 24.0)),
                    );
                    table.setHeaderView(Some(&header));
                }
            } else {
                table.setHeaderView(None);
            }
            true
        }
        (PropKind::ShowGrid, PropValue::Bool(show)) => {
            with_state(id, |state| state.show_grid = *show);
            table.setGridStyleMask(if *show {
                NSTableViewGridLineStyle::SolidVerticalGridLineMask
                    | NSTableViewGridLineStyle::SolidHorizontalGridLineMask
            } else {
                NSTableViewGridLineStyle::GridNone
            });
            true
        }
        (PropKind::WordWrap, PropValue::Bool(wrap)) => {
            with_state(id, |state| state.word_wrap = *wrap);
            // Existing label views are rebuilt by reloadData, so this reaches
            // the cells the new setting has to affect. Reloading drops the
            // selection, which the program has not revoked.
            let was_suppressed = backend.suppress_echo;
            backend.suppress_echo = true;
            table.reloadData();
            let selection = with_state(id, |state| state.selection.clone());
            select_rows(table, id, &selection);
            backend.suppress_echo = was_suppressed;
            layout_cells(backend, id, scroll, true);
            true
        }
        (PropKind::RowHeight, PropValue::Int(height)) => {
            let height = (*height).clamp(0, i32::MAX as i64) as f64;
            with_state(id, |state| state.row_height = height);
            table.setRowHeight(height);
            layout_cells(backend, id, scroll, false);
            true
        }
        (PropKind::NoSelection, PropValue::Bool(no_selection)) => {
            with_state(id, |state| state.no_selection = *no_selection);
            if *no_selection {
                let was_suppressed = backend.suppress_echo;
                backend.suppress_echo = true;
                unsafe { table.deselectAll(None) };
                backend.suppress_echo = was_suppressed;
            }
            true
        }
        _ => false,
    }
}

fn parse_alignment(value: Option<&str>) -> NSTextAlignment {
    match value.map(str::trim) {
        Some("right") => NSTextAlignment::Right,
        Some("center") => NSTextAlignment::Center,
        _ => NSTextAlignment::Left,
    }
}

fn parse_columns(columns: &[Vec<String>]) -> Vec<ColumnSpec> {
    columns
        .iter()
        .map(|column| ColumnSpec {
            title: column.first().cloned().unwrap_or_default(),
            weight: column
                .get(1)
                .and_then(|weight| weight.trim().parse().ok())
                .unwrap_or(1),
            width: column
                .get(2)
                .and_then(|width| width.trim().parse().ok())
                .filter(|width| *width > 0)
                .unwrap_or(0),
            align: parse_alignment(column.get(3).map(String::as_str)),
        })
        .collect()
}

/// Divide the viewport width among the columns.
///
/// With no fixed widths the weights split the whole width. Once a column pins
/// a width, the columns are sized exactly: the last one takes any remainder
/// while the total still fits. A total that does not fit keeps its widths and
/// is clipped; the demos only use weights, so this is the conservative arm.
fn column_widths(specs: &[ColumnSpec], usable: i32) -> Vec<i32> {
    if specs.is_empty() || usable <= 0 {
        return vec![0; specs.len()];
    }
    let has_fixed = specs.iter().any(|spec| spec.width > 0);
    if !has_fixed {
        let weights: Vec<i32> = specs.iter().map(|spec| spec.weight).collect();
        return crate::layout::column_widths(&weights, usable);
    }

    let mut widths: Vec<i32> = specs.iter().map(|spec| spec.width.max(0)).collect();
    let fixed_total: i32 = widths.iter().sum();
    let flexible: Vec<usize> = specs
        .iter()
        .enumerate()
        .filter(|(_, spec)| spec.width <= 0)
        .map(|(i, _)| i)
        .collect();

    if !flexible.is_empty() {
        let remaining = (usable - fixed_total).max(0);
        if remaining > 0 {
            let weights: Vec<i32> = flexible.iter().map(|&i| specs[i].weight).collect();
            for (slot, width) in crate::layout::column_widths(&weights, remaining)
                .into_iter()
                .enumerate()
            {
                widths[flexible[slot]] = width;
            }
        } else {
            for &i in &flexible {
                widths[i] = 100;
            }
        }
    }

    let total: i32 = widths.iter().sum();
    if total <= usable {
        if let Some(last) = widths.len().checked_sub(1) {
            widths[last] += usable - total;
        }
    }
    widths
}

/// Recompute the native column widths against the scroll view's viewport.
fn refit_columns(id: EltId, scroll: &NSScrollView) {
    let Some(document) = scroll.documentView() else {
        return;
    };
    let Some(table) = document.downcast_ref::<NSTableView>() else {
        return;
    };
    let (specs, last) = with_state(id, |state| (state.columns.clone(), state.refit.clone()));
    if specs.is_empty() {
        return;
    }
    let usable = scroll.contentView().bounds().size.width.round() as i32;
    if usable <= 0 {
        return;
    }
    if let Some((width, previous)) = last {
        if width == usable && previous == specs {
            return;
        }
    }

    let widths = column_widths(&specs, usable);
    let columns = table.tableColumns();
    if columns.count() != widths.len() {
        return;
    }
    for (i, width) in widths.into_iter().enumerate() {
        let column = columns.objectAtIndex(i);
        column.setWidth(width.max(1) as f64);
    }
    with_state(id, |state| state.refit = Some((usable, specs)));
}

/// Select the stored rows, dropping any that a shrunken table no longer has.
fn select_rows(table: &NSTableView, id: EltId, rows: &[usize]) {
    let row_count = with_state(id, |state| state.rows.len());
    let indexes = NSMutableIndexSet::indexSet();
    for &row in rows {
        if row < row_count {
            indexes.addIndex(row);
        }
    }
    table.selectRowIndexes_byExtendingSelection(&indexes, false);
}

/// Position the native widgets that belong to cells. `restack` moves them to
/// the top of the table's subviews after a reload has (re)created row views
/// that could otherwise cover them.
fn layout_cells(backend: &AppKitBackend, id: EltId, scroll: &NSScrollView, restack: bool) {
    let Some(document) = scroll.documentView() else {
        return;
    };
    let Some(table) = document.downcast_ref::<NSTableView>() else {
        return;
    };
    let cells: Vec<(usize, usize, EltId)> = with_state(id, |state| {
        state
            .cells
            .iter()
            .map(|(&(row, column), &child)| (row, column, child))
            .collect()
    });
    let (row_count, column_count) = with_state(id, |state| (state.rows.len(), state.columns.len()));

    for (row, column, child) in cells {
        let Some(child_view) = backend.widgets.get(&child) else {
            continue;
        };
        if row >= row_count || column >= column_count {
            child_view.setHidden(true);
            continue;
        }
        let cell = table.frameOfCellAtColumn_row(column as isize, row as isize);
        let frame = NSRect::new(
            NSPoint::new(cell.origin.x + 2.0, cell.origin.y + 2.0),
            NSSize::new(
                (cell.size.width - 4.0).max(1.0),
                (cell.size.height - 4.0).max(1.0),
            ),
        );
        if !is_direct_subview(child_view, table) {
            child_view.removeFromSuperview();
        }
        if restack || !is_direct_subview(child_view, table) {
            table.addSubview_positioned_relativeTo(child_view, NSWindowOrderingMode::Above, None);
        }
        child_view.setFrame(frame);
        child_view.setHidden(false);
    }
}

fn is_direct_subview(view: &NSView, parent: &NSTableView) -> bool {
    match unsafe { view.superview() } {
        Some(superview) => {
            Retained::as_ptr(&superview) as usize == parent as *const NSTableView as usize
        }
        None => false,
    }
}

/// Called by the backend for `SetCell`: remember the child and (re)position it.
pub(super) fn set_cell(
    backend: &mut AppKitBackend,
    table: EltId,
    child: EltId,
    row: usize,
    column: usize,
) {
    let replaced = TABLES.with(|tables| {
        let mut tables = tables.borrow_mut();
        let state = tables.entry(table).or_default();
        state.cells.insert((row, column), child)
    });
    if let Some(old) = replaced {
        if old != child {
            if let Some(view) = backend.widgets.get(&old) {
                view.removeFromSuperview();
            }
        }
    }
    let Some(view) = backend.widgets.get(&table) else {
        return;
    };
    let Some(scroll) = view.downcast_ref::<NSScrollView>() else {
        return;
    };
    layout_cells(backend, table, scroll, true);
}

/// Called by the backend before a node is destroyed. A table drops its cell
/// mappings and detaches its children; a child in a cell leaves its table.
pub(super) fn forget(backend: &mut AppKitBackend, id: EltId) {
    let children = TABLES.with(|tables| {
        let mut tables = tables.borrow_mut();
        tables
            .remove(&id)
            .map(|state| state.cells.into_values().collect::<Vec<EltId>>())
    });
    if let Some(children) = children {
        for child in children {
            if let Some(view) = backend.widgets.get(&child) {
                view.removeFromSuperview();
            }
        }
        return;
    }
    TABLES.with(|tables| {
        for state in tables.borrow_mut().values_mut() {
            state.cells.retain(|_, child| *child != id);
        }
    });
}
