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
//!
//! Cell strings may also carry the decoration markup Qt's table understands:
//! `\u{1}icon=…;fg=#rrggbb;bg=#rrggbb;bold=1;align=right;progress=123\u{2}text`.
//! The prefix is parsed here (the Qt5 port is the specification) and turned
//! into a real `NSTableCellView` with an optional background box, icon view,
//! styled label or `NSProgressIndicator`. `rowheight` overrides are collected
//! per row and reported through the delegate's `tableView:heightOfRow:`.
//!
//! A column set with fixed widths wider than the viewport scrolls sideways:
//! the table's frame grows to the sum of the columns and the scroll view keeps
//! a horizontal scroller. Legacy scrollers are requested so the vertical one
//! reserves its own strip instead of covering the rightmost column.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use super::super::{support, AppKitBackend};
use crate::tree::{EltId, Event};
use crate::types::{Color, PropKind, PropValue, QueryKind};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{define_class, msg_send, AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSBorderType, NSBox, NSBoxType, NSColor, NSControlSize,
    NSControlTextEditingDelegate, NSEvent, NSFont, NSFontAttributeName,
    NSForegroundColorAttributeName, NSImage, NSImageView, NSLineBreakMode, NSProgressIndicator,
    NSProgressIndicatorStyle, NSScrollView, NSScrollerStyle, NSTableCellView, NSTableColumn,
    NSTableColumnResizingOptions, NSTableHeaderView, NSTableRowView, NSTableView,
    NSTableViewColumnAutoresizingStyle, NSTableViewDataSource, NSTableViewDelegate,
    NSTableViewGridLineStyle, NSTableViewStyle, NSTextAlignment, NSTextField, NSTitlePosition,
    NSView, NSWindowOrderingMode,
};
use objc2_foundation::{
    NSAttributedString, NSData, NSMutableAttributedString, NSMutableIndexSet, NSNotification,
    NSObjectProtocol, NSPoint, NSRange, NSRect, NSSize,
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
    /// Per-row heights carried by a cell's `rowheight=` markup. A row that
    /// declares the table's default height has no entry.
    row_height_overrides: HashMap<usize, i32>,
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
            row_height_overrides: HashMap::new(),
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
            table_view: &NSTableView,
            table_column: Option<&NSTableColumn>,
            row: isize,
        ) -> Option<Retained<NSView>> {
            (|| {
                let row = usize::try_from(row).ok()?;
                let column = column_index(table_column)?;
                let id = self.ivars().id;
                let (raw, align, wrap, has_widget) = with_state(id, |state| {
                    let raw = state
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
                        raw,
                        align,
                        state.word_wrap,
                        state.cells.contains_key(&(row, column)),
                    )
                });
                let mut markup = parse_cell_markup(&raw);
                // A native cell widget draws the cell; the label underneath must
                // not show its text around the widget's edges.
                if has_widget {
                    markup.text.clear();
                }
                let mtm = MainThreadMarker::new().expect("table delegate runs on the main thread");
                Some(make_cell_view(
                    table_view, row, column, &markup, align, wrap, mtm,
                ))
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

        #[unsafe(method(tableView:heightOfRow:))]
        fn height_of_row(&self, _table_view: &NSTableView, row: isize) -> f64 {
            with_state(self.ivars().id, |state| {
                usize::try_from(row)
                    .ok()
                    .and_then(|row| state.row_height_overrides.get(&row).copied())
                    .map_or(state.row_height, |height| height as f64)
            })
        }

        #[unsafe(method(tableView:didAddRowView:forRow:))]
        fn did_add_row_view(
            &self,
            table_view: &NSTableView,
            _row_view: &NSTableRowView,
            row: isize,
        ) {
            let Ok(row) = usize::try_from(row) else { return };
            self.ivars().with(|backend, id| {
                raise_row_cells(backend, id, table_view, row);
            });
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
            let point = self.convertPoint_fromView(event.locationInWindow(), None);
            let row = usize::try_from(self.rowAtPoint(point)).ok();
            let _: () = unsafe { msg_send![super(self), rightMouseDown: event] };
            let id = self.ivars().id;
            self.ivars().with(|backend, _| {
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
    // Legacy scrollers reserve their own strip, so an overlay vertical scroller
    // cannot hide the rightmost column of a wide table.
    scroll.setScrollerStyle(NSScrollerStyle::Legacy);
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
    table.setStyle(NSTableViewStyle::Plain);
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
                state.row_height_overrides = collect_row_heights(rows, state.row_height);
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
            refit_columns(id, scroll);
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
            refit_columns(id, scroll);
            layout_cells(backend, id, scroll, true);
            true
        }
        (PropKind::RowHeight, PropValue::Int(height)) => {
            let height = (*height).clamp(0, i32::MAX as i64) as f64;
            with_state(id, |state| state.row_height = height);
            table.setRowHeight(height);
            // Rows without an override follow the delegate back to the new
            // default; overriding rows keep their marked height.
            let row_count = with_state(id, |state| state.rows.len());
            if row_count > 0 {
                let indexes = NSMutableIndexSet::indexSet();
                for row in 0..row_count {
                    indexes.addIndex(row);
                }
                table.noteHeightOfRowsWithIndexesChanged(&indexes);
            }
            refit_columns(id, scroll);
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
        (PropKind::ScrollBar, PropValue::Bool(show)) => {
            scroll.setHasVerticalScroller(*show);
            // The legacy scroller reserves a strip, so hiding it widens the
            // area the columns divide.
            refit_columns(id, scroll);
            layout_cells(backend, id, scroll, false);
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

/// A cell string's optional decoration prefix, mirroring the Qt5 port:
/// `\u{1}icon=…;fg=#rrggbb;bg=#rrggbb;bold=1;align=right;progress=123\u{2}text`.
#[derive(Default)]
struct CellMarkup {
    icon: Option<String>,
    fg: Option<Color>,
    bg: Option<Color>,
    bold: bool,
    align: Option<NSTextAlignment>,
    /// Tenths of a percent, as the progress bar's 0..1000 range.
    progress: Option<i32>,
    /// Draw the progress bar disabled/grey (paused or errored torrents).
    disabled: bool,
    /// Explicit height for this row.
    rowheight: Option<i32>,
    text: String,
}

fn parse_cell_markup(raw: &str) -> CellMarkup {
    let Some(rest) = raw.strip_prefix('\u{1}') else {
        return CellMarkup {
            text: raw.to_string(),
            ..CellMarkup::default()
        };
    };
    let Some(end) = rest.find('\u{2}') else {
        // An opening marker without its closing one is literal text.
        return CellMarkup {
            text: raw.to_string(),
            ..CellMarkup::default()
        };
    };
    let mut markup = CellMarkup {
        text: rest[end + 1..].to_string(),
        ..CellMarkup::default()
    };
    for pair in rest[..end].split(';') {
        let Some((key, value)) = pair.split_once('=') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "icon" => markup.icon = Some(value.to_string()),
            "fg" => markup.fg = parse_hex_color(value),
            "bg" => markup.bg = parse_hex_color(value),
            "bold" => markup.bold = value == "1" || value == "true",
            "align" => markup.align = Some(parse_alignment(Some(value))),
            "progress" => markup.progress = value.parse::<i32>().ok().map(|v| v.clamp(0, 1000)),
            "disabled" => markup.disabled = value == "1" || value == "true",
            "rowheight" => markup.rowheight = value.parse::<i32>().ok().filter(|v| *v > 0),
            _ => {}
        }
    }
    markup
}

/// `#rrggbb`, or `#aarrggbb` (the alpha is ignored: the cell's colours are
/// opaque).
fn parse_hex_color(value: &str) -> Option<Color> {
    let hex = value.strip_prefix('#')?;
    let hex = if hex.len() == 8 { &hex[2..] } else { hex };
    if hex.len() != 6 {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    Some(Color::Custom(byte(0)?, byte(2)?, byte(4)?))
}

/// Collect the explicit row heights from the cells of `rows`. The last cell in
/// a row carrying `rowheight=` wins, and a value equal to the table's default
/// needs no override.
fn collect_row_heights(rows: &[Vec<String>], default: f64) -> HashMap<usize, i32> {
    let mut heights = HashMap::new();
    for (row, cells) in rows.iter().enumerate() {
        let mut height = None;
        for raw in cells {
            let markup = parse_cell_markup(raw);
            if markup.rowheight.is_some() {
                height = markup.rowheight;
            }
        }
        if let Some(height) = height {
            if height as f64 != default {
                heights.insert(row, height);
            }
        }
    }
    heights
}

/// Build the `NSTableCellView` one cell asks for: background, icon, styled
/// label, or a progress bar when the markup carries `progress=`.
fn make_cell_view(
    table_view: &NSTableView,
    row: usize,
    column: usize,
    markup: &CellMarkup,
    column_align: NSTextAlignment,
    wrap: bool,
    mtm: MainThreadMarker,
) -> Retained<NSView> {
    let cell = table_view.frameOfCellAtColumn_row(column as isize, row as isize);
    let width = if cell.size.width > 0.0 {
        cell.size.width
    } else {
        table_view.rectOfColumn(column as isize).size.width.max(1.0)
    };
    let height = if cell.size.height > 0.0 {
        cell.size.height
    } else {
        table_view.rowHeight().max(1.0)
    };
    let bounds = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, height));
    let view = NSTableCellView::initWithFrame(mtm.alloc(), bounds);

    if let Some(bg) = markup.bg {
        let background = NSBox::initWithFrame(mtm.alloc(), bounds);
        background.setBoxType(NSBoxType::Custom);
        background.setTitlePosition(NSTitlePosition::NoTitle);
        background.setTransparent(false);
        background.setBorderWidth(0.0);
        background.setCornerRadius(0.0);
        background.setContentViewMargins(NSSize::new(0.0, 0.0));
        background.setFillColor(&ns_color(bg));
        background.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        view.addSubview(&background);
    }

    if let Some(progress) = markup.progress {
        let bar_height = (height - 6.0).clamp(6.0, 20.0);
        let bar = NSProgressIndicator::initWithFrame(
            mtm.alloc(),
            NSRect::new(
                NSPoint::new(4.0, (height - bar_height) / 2.0),
                NSSize::new((width - 8.0).max(1.0), bar_height),
            ),
        );
        bar.setStyle(NSProgressIndicatorStyle::Bar);
        bar.setIndeterminate(false);
        bar.setMinValue(0.0);
        bar.setMaxValue(1000.0);
        bar.setDoubleValue(progress as f64);
        bar.setControlSize(NSControlSize::Small);
        // `NSProgressIndicator` is a plain `NSView` (no `setEnabled:`), so a
        // disabled cell is shown dimmed, which is how the Qt bar reads too.
        if markup.disabled {
            bar.setAlphaValue(0.4);
        }
        bar.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewMinYMargin
                | NSAutoresizingMaskOptions::ViewMaxYMargin,
        );
        view.addSubview(&bar);
        return Retained::into_super(view);
    }

    let label = NSTextField::labelWithString(&support::ns_string(&markup.text), mtm);
    label.setUsesSingleLineMode(!wrap);
    label.setLineBreakMode(if wrap {
        NSLineBreakMode::ByWordWrapping
    } else {
        NSLineBreakMode::ByTruncatingTail
    });
    label.setMaximumNumberOfLines(if wrap { 0 } else { 1 });
    label.sizeToFit();
    let natural = label.frame().size.height.max(1.0);

    let mut icon_width = 0.0;
    let mut icon_view = None;
    if let Some(name) = &markup.icon {
        if let Some(bytes) = crate::icon::icon_bytes(name) {
            let data = NSData::with_bytes(bytes);
            if let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) {
                let (pixel_width, pixel_height) = png_pixels(bytes).unwrap_or_else(|| {
                    let size = image.size();
                    (size.width as u32, size.height as u32)
                });
                // Embedded PNGs are 1x. Shrink an icon that would not fit the
                // row, but never stretch a small one.
                let scale = ((height - 8.0) / pixel_height as f64).clamp(0.1, 1.0);
                let icon_height = (pixel_height as f64 * scale).max(1.0);
                icon_width = (pixel_width as f64 * scale).max(1.0);
                image.setSize(NSSize::new(icon_width, icon_height));
                let image_view = NSImageView::initWithFrame(
                    mtm.alloc(),
                    NSRect::new(NSPoint::new(4.0, 0.0), NSSize::new(icon_width, icon_height)),
                );
                image_view.setImage(Some(&image));
                icon_view = Some((image_view, icon_height));
                icon_width += 4.0;
            }
        }
    }

    let text_x = if icon_width > 0.0 {
        icon_width + 4.0
    } else {
        4.0
    };
    let label_width = (width - text_x - 4.0).max(1.0);
    // `NSTextField` draws its line at the top of a frame taller than the text,
    // so a row made tall by `rowheight=` would leave the text hanging above a
    // centred icon. A single line (the common case) is therefore given its
    // natural height and centred; a block that really wraps keeps filling the
    // cell and starts at its top, like the rest of the port's labels.
    let fitted = label.sizeThatFits(NSSize::new(label_width, height));
    let centered = !wrap || fitted.height <= natural * 1.25;
    let block_height = if centered {
        natural.min(height)
    } else {
        height
    };
    let block_y = if centered {
        (height - block_height) / 2.0
    } else {
        0.0
    };

    if let Some((image_view, icon_height)) = icon_view {
        let icon_y = if centered {
            block_y + ((block_height - icon_height) / 2.0).max(0.0)
        } else {
            ((natural - icon_height) / 2.0).max(0.0)
        };
        image_view.setFrame(NSRect::new(
            NSPoint::new(4.0, icon_y),
            NSSize::new(icon_width - 4.0, icon_height),
        ));
        image_view.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewMaxXMargin
                | NSAutoresizingMaskOptions::ViewMinYMargin
                | NSAutoresizingMaskOptions::ViewMaxYMargin,
        );
        view.addSubview(&image_view);
    }

    label.setFrame(NSRect::new(
        NSPoint::new(text_x, block_y),
        NSSize::new(label_width, block_height),
    ));
    label.setAutoresizingMask(if centered {
        NSAutoresizingMaskOptions::ViewWidthSizable
            | NSAutoresizingMaskOptions::ViewMinYMargin
            | NSAutoresizingMaskOptions::ViewMaxYMargin
    } else {
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable
    });
    if markup.bold || markup.fg.is_some() {
        let styled = styled_text(&markup.text, markup.bold, markup.fg, &label);
        label.setAttributedStringValue(&styled);
    }
    label.setAlignment(markup.align.unwrap_or(column_align));
    view.addSubview(&label);
    // NSTableCellView recolours its textField outlet for selection; without
    // this link the label keeps the wrong colour (or vanishes) on a selected
    // row. The outline view does the same for its cells.
    unsafe { view.setTextField(Some(&label)) };
    Retained::into_super(view)
}

/// The label text with a bold face and/or a foreground colour. The paragraph
/// alignment is left to the label's own `alignment` property.
fn styled_text(
    text: &str,
    bold: bool,
    fg: Option<Color>,
    label: &NSTextField,
) -> Retained<NSAttributedString> {
    let string = support::ns_string(text);
    let attributed =
        NSMutableAttributedString::initWithString(NSMutableAttributedString::alloc(), &string);
    let length = attributed.length();
    if length > 0 {
        let range = NSRange::from(0..length);
        let size = label
            .font()
            .map_or(NSFont::labelFontSize(), |font| font.pointSize());
        let font = if bold {
            NSFont::boldSystemFontOfSize(size)
        } else {
            NSFont::systemFontOfSize(size)
        };
        let color = fg.map_or_else(NSColor::labelColor, ns_color);
        unsafe {
            attributed.addAttribute_value_range(NSFontAttributeName, as_object(&*font), range);
            attributed.addAttribute_value_range(
                NSForegroundColorAttributeName,
                as_object(&*color),
                range,
            );
        }
    }
    Retained::into_super(attributed)
}

fn ns_color(color: Color) -> Retained<NSColor> {
    match color {
        Color::Custom(red, green, blue) => NSColor::colorWithSRGBRed_green_blue_alpha(
            red as f64 / 255.0,
            green as f64 / 255.0,
            blue as f64 / 255.0,
            1.0,
        ),
        Color::White => NSColor::whiteColor(),
        Color::Red => NSColor::redColor(),
        Color::Green => NSColor::greenColor(),
        Color::Blue => NSColor::blueColor(),
        Color::Inherit | Color::Black => NSColor::blackColor(),
    }
}

/// Erase the static type of an object for an untyped attribute value.
fn as_object<T: objc2::Message>(object: &T) -> &AnyObject {
    unsafe { &*(object as *const T as *const AnyObject) }
}

/// The pixel dimensions in a PNG's IHDR chunk, like the `<Image>` widget.
fn png_pixels(bytes: &[u8]) -> Option<(u32, u32)> {
    const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
    if bytes.len() < 24 || &bytes[..8] != SIGNATURE || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
    let height = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
    Some((width, height))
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

/// Divide the viewport width among the columns and report the document width
/// they need.
///
/// With no fixed widths the weights split the whole width. Once a column pins
/// a width, the columns are sized exactly: the last one takes any remainder
/// while the total still fits. A total that does not fit keeps its widths and
/// becomes the document width, which is what makes the table scroll sideways
/// instead of clipping.
fn column_widths(specs: &[ColumnSpec], usable: i32) -> (Vec<i32>, i32) {
    if specs.is_empty() || usable <= 0 {
        return (vec![0; specs.len()], 0);
    }
    let has_fixed = specs.iter().any(|spec| spec.width > 0);
    if !has_fixed {
        let weights: Vec<i32> = specs.iter().map(|spec| spec.weight).collect();
        return (crate::layout::column_widths(&weights, usable), usable);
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

    let mut total: i32 = widths.iter().sum();
    if total <= usable {
        if let Some(last) = widths.len().checked_sub(1) {
            widths[last] += usable - total;
        }
        total = usable;
    }
    (widths, total)
}

/// Height of `row_count` rows with the default and per-row overrides.
fn rows_height(row_count: usize, default: f64, overrides: &HashMap<usize, i32>) -> f64 {
    let default = default.max(0.0);
    (0..row_count)
        .map(|row| {
            overrides
                .get(&row)
                .map_or(default, |height| (*height).max(0) as f64)
        })
        .sum()
}

/// Total height of all rows. AppKit does not reliably keep the document view's
/// frame in step with view-based row heights when rows are replaced or row
/// heights change, so the table computes it from its own model.
fn document_height(id: EltId) -> f64 {
    with_state(id, |state| {
        rows_height(
            state.rows.len(),
            state.row_height,
            &state.row_height_overrides,
        )
    })
}

/// Size the document view to at least the viewport on both axes, then clamp
/// the clip view's scroll origin. Keeping the document origin at zero and the
/// height at least the viewport's is what makes a short, constrained table
/// place its rows at the top instead of inheriting a stale scroll position.
fn sync_document_frame(
    id: EltId,
    scroll: &NSScrollView,
    table: &NSTableView,
    document_width: f64,
) {
    let clip = scroll.contentView();
    let viewport = clip.bounds().size;
    let rows_height = document_height(id);
    let height = rows_height.max(viewport.height).max(0.0);
    let width = document_width.max(viewport.width).max(0.0);
    let frame = table.frame();
    let size = NSSize::new(width, height);
    if (frame.size.width - width).abs() > 0.5
        || (frame.size.height - height).abs() > 0.5
        || frame.origin.x.abs() > 0.5
        || frame.origin.y.abs() > 0.5
    {
        table.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), size));
    }

    let clip_bounds = clip.bounds();
    let max_x = (width - clip_bounds.size.width).max(0.0);
    let max_y = (height - clip_bounds.size.height).max(0.0);
    let origin = clip_bounds.origin;
    let x = origin.x.clamp(0.0, max_x);
    let y = origin.y.clamp(0.0, max_y);
    if (x - origin.x).abs() > 0.5 || (y - origin.y).abs() > 0.5 {
        clip.scrollToPoint(NSPoint::new(x, y));
        scroll.reflectScrolledClipView(&clip);
    }
}

/// Recompute the native column widths against the scroll view's viewport and
/// reconcile the document view's frame and clip origin on every layout/reload.
fn refit_columns(id: EltId, scroll: &NSScrollView) {
    let Some(document) = scroll.documentView() else {
        return;
    };
    let Some(table) = document.downcast_ref::<NSTableView>() else {
        return;
    };
    let (specs, last) = with_state(id, |state| (state.columns.clone(), state.refit.clone()));
    let usable = scroll.contentView().bounds().size.width.round() as i32;

    let (mut total, mut changed) = (usable.max(0), false);
    if usable > 0 && !specs.is_empty() {
        changed = !matches!(&last, Some((width, previous)) if *width == usable && previous == &specs);
        if changed {
            let (widths, computed_total) = column_widths(&specs, usable);
            let columns = table.tableColumns();
            if columns.count() == widths.len() {
                for (i, width) in widths.into_iter().enumerate() {
                    let column = columns.objectAtIndex(i);
                    column.setWidth(width.max(1) as f64);
                }
                total = computed_total;
                with_state(id, |state| state.refit = Some((usable, specs.clone())));
            } else {
                changed = false;
            }
        } else if let Some((_, previous)) = last {
            total = column_widths(&previous, usable).1;
        }
    }
    if changed {
        // A fixed-width set wider than the viewport grows the document view and
        // asks for a horizontal scroller; one that fits shrinks back to the
        // viewport so no stale scroll range remains.
        scroll.setHasHorizontalScroller(total > usable);
    }
    sync_document_frame(id, scroll, table, total.max(usable) as f64);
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
        // Match the 4pt inset the delegate-rendered cell view gives its label
        // and icon, so native cell widgets have the same padding.
        const CELL_PADDING: f64 = 4.0;
        let frame = NSRect::new(
            NSPoint::new(
                cell.origin.x + CELL_PADDING,
                cell.origin.y + CELL_PADDING,
            ),
            NSSize::new(
                (cell.size.width - 2.0 * CELL_PADDING).max(1.0),
                (cell.size.height - 2.0 * CELL_PADDING).max(1.0),
            ),
        );
        if !is_direct_subview(child_view, table) || restack {
            child_view.removeFromSuperview();
        }
        if restack || !is_direct_subview(child_view, table) {
            table.addSubview_positioned_relativeTo(child_view, NSWindowOrderingMode::Above, None);
        }
        child_view.setFrame(frame);
        child_view.setHidden(false);
    }
}

/// Raise a row's native cell widgets above the row view AppKit just added.
/// Cell widgets are direct subviews of the table so they scroll with it; the
/// row view is transparent when unselected, but a selected row paints an opaque
/// selection background that would otherwise hide the widgets underneath it.
fn raise_row_cells(backend: &AppKitBackend, id: EltId, table: &NSTableView, row: usize) {
    let children: Vec<EltId> = with_state(id, |state| {
        state
            .cells
            .iter()
            .filter(|(&(cell_row, _), _)| cell_row == row)
            .map(|(_, &child)| child)
            .collect()
    });
    for child in children {
        let Some(view) = backend.widgets.get(&child) else {
            continue;
        };
        if is_direct_subview(view, table) {
            view.removeFromSuperview();
            table.addSubview_positioned_relativeTo(view, NSWindowOrderingMode::Above, None);
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cell_prefix_is_split_into_its_parts() {
        let markup = parse_cell_markup(
            "\u{1}icon=/tmp/x.png;fg=#2da44e;bg=#aaf7f7f7;bold=1;align=right;progress=123;disabled=1;rowheight=31\u{2}hello",
        );
        assert_eq!(markup.icon.as_deref(), Some("/tmp/x.png"));
        assert_eq!(markup.fg, Some(Color::Custom(0x2d, 0xa4, 0x4e)));
        // Eight-digit colours drop their alpha.
        assert_eq!(markup.bg, Some(Color::Custom(0xf7, 0xf7, 0xf7)));
        assert!(markup.bold);
        assert_eq!(markup.align, Some(NSTextAlignment::Right));
        assert_eq!(markup.progress, Some(123));
        assert!(markup.disabled);
        assert_eq!(markup.rowheight, Some(31));
        assert_eq!(markup.text, "hello");
    }

    #[test]
    fn a_plain_cell_is_all_text() {
        let markup = parse_cell_markup("plain");
        assert_eq!(markup.text, "plain");
        assert!(markup.progress.is_none() && markup.icon.is_none());
    }

    #[test]
    fn a_progress_value_is_clamped() {
        let markup = parse_cell_markup("\u{1}progress=9999\u{2}");
        assert_eq!(markup.progress, Some(1000));
    }

    #[test]
    fn a_row_height_equal_to_the_default_needs_no_override() {
        let rows = vec![
            vec!["\u{1}rowheight=40\u{2}a".to_string()],
            vec!["\u{1}rowheight=24\u{2}b".to_string()],
            vec!["plain".to_string()],
        ];
        let heights = collect_row_heights(&rows, 24.0);
        assert_eq!(heights.get(&0), Some(&40));
        assert_eq!(heights.get(&1), None);
        assert_eq!(heights.get(&2), None);
    }

    #[test]
    fn document_height_sums_default_and_override_rows() {
        let mut overrides = HashMap::new();
        overrides.insert(1, 40);
        assert_eq!(rows_height(0, 24.0, &overrides), 0.0);
        assert_eq!(rows_height(3, 24.0, &overrides), 88.0);
        // Negative heights cannot shrink the document past zero.
        let negative = HashMap::from([(0, -10)]);
        assert_eq!(rows_height(2, 0.0, &negative), 0.0);
    }
}
