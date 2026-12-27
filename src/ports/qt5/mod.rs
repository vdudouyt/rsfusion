//! Qt5 native backend for rsfusion.
//!
//! Adapts the command-driven `InboundUpdate` stream to native Qt5 widgets via
//! the raw `qmini` FFI. Each `Create` allocates a native QWidget of the right
//! subclass (parented under the logical parent), each `SetProp` mutates the
//! widget, and each `Destroy` schedules deletion. Native signals (clicked,
//! textChanged, toggled, …) call back through a raw `*mut Qt5Backend` pointer
//! into the installed event handler using the take/call/put pattern.

mod menu_bar;
mod native_dialogs;
mod widget_shortcuts;
pub mod qmini;
mod tool_bar;
mod tray_icon;
mod widgets;

use crate::menu::MenuItem;
use crate::ports::{Backend, MsgBoxKind, Services};
use crate::tree::{EltId, Event, EventKind, InboundUpdate, OutboundUpdate, WidgetKind};
use crate::types::*;
use qmini::*;
use std::alloc::Layout;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::mem::MaybeUninit;
use std::os::raw::{c_char, c_int};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

const OK_BUTTON: c_int = 0x00000400;
const YES_BUTTON: c_int = 0x00004000;
const NO_BUTTON: c_int = 0x00010000;
const NO_DEFAULT: c_int = 0;

const QEVENT_USER: c_int = 1000;

/// The cross-thread half of `wake()`.
///
/// `window` is an `Option<usize>` rather than a raw pointer so the waker can be
/// `Send + Sync`. The mutex is held across `postEvent`; `Drop` takes the same
/// lock before destroying the window, so a worker can never post to a window
/// that has already been freed.
struct WakeState {
    window: Mutex<Option<usize>>,
    pending: AtomicBool,
}

impl WakeState {
    fn new() -> Self {
        Self {
            window: Mutex::new(None),
            pending: AtomicBool::new(false),
        }
    }
}

/// Post the private wake-up event `wake()` uses. Safe to call from any thread:
/// `QCoreApplication::postEvent` is one of Qt's thread-safe entry points.
unsafe fn post_user_event(window: *mut c_void) {
    if window.is_null() {
        return;
    }
    let event = cpp_operator_new(std::mem::size_of::<QEvent>()) as *mut QEvent;
    std::ptr::write_bytes(event as *mut u8, 0, std::mem::size_of::<QEvent>());
    QEvent_init(event, QEVENT_USER);
    QCoreApplication_postEvent(window as *mut QWidget, event, 0);
}

fn layout_for<T>() -> Layout {
    Layout::from_size_align(std::mem::size_of::<T>(), std::mem::align_of::<T>()).unwrap()
}

fn to_qrect(r: Rect) -> QRect {
    QRect {
        x1: r.x,
        y1: r.y,
        x2: r.x + r.width - 1,
        y2: r.y + r.height - 1,
    }
}

/// One table column as the template declared it. `width == 0` means the column
/// has no fixed width; `align` is a Qt alignment flag (always including the
/// vertical centre bit).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ColumnSpec {
    weight: i32,
    width: i32,
    align: c_int,
}

/// One open window: the widget its children are parented to, and whether it is
/// on screen yet. Before that its size is Qt's placeholder default, so layout
/// must use the declared size instead of asking for the real one.
struct WindowEntry {
    widget: *mut QWidget,
    on_screen: bool,
}

pub struct Qt5Backend {
    app: *mut c_void,
    app_layout: Layout,
    main_window: *mut c_void,
    main_window_layout: Layout,
    central: *mut c_void,
    widgets: HashMap<EltId, *mut c_void>,
    kinds: HashMap<EltId, WidgetKind>,
    combo_options: HashMap<EltId, Vec<String>>,
    ranges: HashMap<EltId, (c_int, c_int)>,
    /// Last selected index requested for each tab bar. Kept because the index
    /// can arrive before the tabs themselves are populated.
    tab_selected: HashMap<EltId, c_int>,
    /// `(foreground, background)`, because one palette carries both and either
    /// can be set on its own. `Color::default()` is `Inherit`, so an absent
    /// entry and an entry of two defaults mean the same thing.
    colors: HashMap<EltId, (crate::types::Color, crate::types::Color)>,
    /// What each table was last told to select. Refilling a table drops its
    /// selection without the model having changed its mind, so the rows have to be
    /// restated afterwards or the view is left disagreeing with the program.
    selections: HashMap<EltId, Vec<usize>>,
    /// What stretch of its text each field was last told to show selected. Kept for
    /// the same reason as `selections`: `setText` drops the selection, and the text
    /// a field is declared with arrives *after* its own props — the model pass sends
    /// it — so a selection applied when it was asked for would land on an empty
    /// field and select nothing.
    sel_ranges: HashMap<EltId, SelRange>,
    /// Each table's column specs, kept because the widths they stand for have to
    /// be recomputed against a width that changes long after the columns were
    /// declared — on a resize, and on a refill that summons a vertical scrollbar.
    column_specs: HashMap<EltId, Vec<ColumnSpec>>,
    /// The (viewport width, specs) each table was last fitted to. A height-only
    /// resize must not re-apply section widths: `setColumnWidth` can move the
    /// horizontal scroll thumb, and opening a detail pane changes only height.
    table_refits: HashMap<EltId, (i32, Vec<ColumnSpec>)>,
    /// Native progress-bar cell widgets, keyed by (table, row, column). Kept so
    /// a repeated `Rows` update mutates the bar in place rather than replacing
    /// it, which flickers and drops the hover state.
    progress_cells: HashMap<(EltId, usize, usize), *mut QProgressBar>,
    /// A table's default row height from `rowheight=`.
    table_row_heights: HashMap<EltId, i32>,
    /// Per-row overrides carried by a cell's `rowheight=` markup (the filter
    /// sidebar's section gaps).
    row_height_overrides: HashMap<(EltId, usize), i32>,
    /// Text fields that already carry their leading-icon action. `addAction`
    /// has no "replace" spelling, so a repeated prop would stack magnifiers.
    leading_icons: HashSet<EltId>,
    /// Each table's viewport, so a resize of one can be traced back to its node. The
    /// viewport is a child Qt made, not a widget this port created, so it is in no
    /// other map here.
    table_viewports: Vec<(*mut c_void, EltId)>,
    /// Native widgets placed into table cells, keyed by the child node.
    table_cells: HashMap<EltId, (EltId, usize, usize)>,
    /// Latest canvas commands for each self-drawn node. Kept until the next
    /// paint event, because a QWidget can only be painted from inside it.
    canvases: HashMap<EltId, (i32, i32, Vec<crate::canvas::DrawCommand>)>,
    event_handler: Option<Box<dyn FnMut(&mut Qt5Backend, EltId, Event)>>,
    pending_outbound: Vec<OutboundUpdate>,
    suppress_echo: bool,
    /// An explicit `focus` request waiting for its window to be shown.
    pending_focus: Option<EltId>,
    argc: Box<c_int>,
    argv: Box<[*mut c_char; 2]>,
    argv_str: Box<[u8]>,
    font_metrics: *mut QFontMetrics,
    window_size: Option<(c_int, c_int)>,
    texts: HashMap<EltId, String>,
    /// The URL of each `<Hyperlink>`, so a later `Text` update keeps its anchor.
    hrefs: HashMap<EltId, String>,
    /// Window widgets from the main window outwards, one entry per open dialog.
    /// New widgets are parented to the top entry, and `exec_modal`/`end_modal`
    /// act on it, so nested dialogs unwind in order.
    window_stack: Vec<WindowEntry>,
    /// One shared event filter watching every window for resizes. Owned, not just
    /// pointed at: nothing else can free what it carries.
    resize_filter: Option<EventFilter>,
    /// Application-wide filter that intercepts KeyPress events for
    /// widget-scoped shortcuts before focused controls handle them.
    shortcut_filter: Option<EventFilter>,
    /// Widget-scoped shortcut bindings keyed by target node.
    widget_shortcuts: HashMap<EltId, Vec<crate::shortcut::Shortcut>>,
    /// Native widget pointer currently carrying IME preedit text, if any.
    ime_widget: Option<usize>,
    wake_state: Arc<WakeState>,
    root_id: Option<EltId>,
    main_window_registered: bool,
    /// Set by `quit()`; `run_event_loop` is a hand-rolled `processEvents` loop,
    /// so QCoreApplication::quit alone would not unwind it.
    quitting: bool,
}

impl Qt5Backend {
    pub fn new() -> Self {
        let mut backend = Qt5Backend {
            app: std::ptr::null_mut(),
            app_layout: layout_for::<QApplication>(),
            main_window: std::ptr::null_mut(),
            main_window_layout: layout_for::<QMainWindow>(),
            central: std::ptr::null_mut(),
            widgets: HashMap::new(),
            kinds: HashMap::new(),
            combo_options: HashMap::new(),
            ranges: HashMap::new(),
            tab_selected: HashMap::new(),
            colors: HashMap::new(),
            selections: HashMap::new(),
            sel_ranges: HashMap::new(),
            column_specs: HashMap::new(),
            table_refits: HashMap::new(),
            progress_cells: HashMap::new(),
            table_row_heights: HashMap::new(),
            row_height_overrides: HashMap::new(),
            leading_icons: HashSet::new(),
            table_viewports: Vec::new(),
            table_cells: HashMap::new(),
            canvases: HashMap::new(),
            event_handler: None,
            pending_outbound: Vec::new(),
            suppress_echo: false,
            pending_focus: None,
            argc: Box::new(1),
            argv: Box::new([std::ptr::null_mut(); 2]),
            argv_str: b"rsfusion\0".to_vec().into_boxed_slice(),
            font_metrics: std::ptr::null_mut(),
            window_size: None,
            texts: HashMap::new(),
            hrefs: HashMap::new(),
            window_stack: Vec::new(),
            resize_filter: None,
            shortcut_filter: None,
            widget_shortcuts: HashMap::new(),
            ime_widget: None,
            wake_state: Arc::new(WakeState::new()),
            root_id: None,
            main_window_registered: false,
            quitting: false,
        };
        unsafe { backend.init_qt() };
        if !backend.central.is_null() {
            // Post wake events to the central widget: its resize filter is also
            // the hook that drains the mpsc queue while a QDialog::exec nested
            // loop is running (where `run_event_loop` is not being pumped).
            *backend
                .wake_state
                .window
                .lock()
                .expect("qt wake mutex poisoned") = Some(backend.central as usize);
        }
        backend
    }

    unsafe fn init_qt(&mut self) {
        let app = std::alloc::alloc_zeroed(self.app_layout) as *mut QApplication;
        self.argv[0] = self.argv_str.as_ptr() as *mut c_char;
        self.argv[1] = std::ptr::null_mut();
        QApplication_init(app, &mut *self.argc, self.argv.as_mut_ptr(), 0);
        self.app = app as *mut c_void;

        let window = std::alloc::alloc_zeroed(self.main_window_layout) as *mut QMainWindow;
        QMainWindow_init(window, std::ptr::null_mut(), 0);
        self.main_window = window as *mut c_void;

        let central = cpp_operator_new(std::mem::size_of::<QWidget>()) as *mut QWidget;
        std::ptr::write_bytes(central as *mut u8, 0, std::mem::size_of::<QWidget>());
        QWidget_init(central, std::ptr::null_mut(), 0);
        QMainWindow_setCentralWidget(window, central);
        self.central = central as *mut c_void;

        let font = std::alloc::alloc_zeroed(layout_for::<QFont>()) as *mut QFont;
        QApplication_font(font);
        let fm = std::alloc::alloc_zeroed(layout_for::<QFontMetrics>()) as *mut QFontMetrics;
        QFontMetrics_init(fm, font);
        QFont_destroy(font);
        std::alloc::dealloc(font as *mut u8, layout_for::<QFont>());
        self.font_metrics = fm as *mut QFontMetrics;
    }

    /// Allocate zeroed memory for a Qt child object using C++ `operator new`,
    /// so Qt's parent destructor can `delete` it without a mismatch.
    ///
    /// "Child" is the usual case, not a guarantee: a caller that gives the object
    /// no parent — or allocates a value type like `QKeySequence`, which has no
    /// parent to give — owns the memory itself and has to free it. Nothing here
    /// distinguishes the two, so check the parent before assuming Qt will.
    fn alloc_child<T>(&self) -> *mut T {
        unsafe {
            let ptr = cpp_operator_new(std::mem::size_of::<T>());
            std::ptr::write_bytes(ptr, 0, std::mem::size_of::<T>());
            ptr as *mut T
        }
    }

    /// Invoke the installed event handler.
    ///
    /// The handler is owned by `self` yet needs `&mut self` to push updates
    /// back, so it is called through a raw pointer rather than moved out of the
    /// backend. Dispatch has to stay re-entrant: a modal dialog runs a nested
    /// event loop from inside this call, and every click and keystroke in that
    /// dialog arrives while the outer call is still on the stack — taking the
    /// handler out would silently drop them. Echoes from programmatic property
    /// writes are filtered by `suppress_echo`, not by hiding the handler.
    ///
    /// Safe because the handler is installed once, before the event loop
    /// starts, and never replaced while events are being dispatched.
    pub fn fire_event(&mut self, id: EltId, event: Event) {
        let Some(handler) = self.event_handler.as_mut() else {
            return;
        };
        let handler: *mut Box<dyn FnMut(&mut Qt5Backend, EltId, Event)> = handler;
        unsafe { (*handler)(self, id, event) };
    }

    /// Re-divide `id`'s width among its columns, if it is a table that has weights
    /// for them yet. Safe to call for any id at any time; see `apply_column_widths`.
    unsafe fn refit_columns(&mut self, id: EltId) {
        let (Some(&widget), Some(specs)) = (self.widgets.get(&id), self.column_specs.get(&id))
        else {
            return;
        };
        let table = widget as *mut QTableWidget;
        let viewport = QAbstractScrollArea_viewport(table as *const c_void);
        if viewport.is_null() {
            return;
        }
        let rect = QWidget_contentsRect(viewport);
        let usable = rect.x2 - rect.x1 + 1;
        if usable <= 0 {
            return;
        }
        if let Some((last_width, last_specs)) = self.table_refits.get(&id) {
            if *last_width == usable && last_specs == specs {
                return;
            }
        }
        apply_column_widths(table, specs);
        self.table_refits.insert(id, (usable, specs.clone()));
        self.layout_table_cells(id);
    }

    /// Drop every native progress bar belonging to `table`, handing the cells
    /// back to the item model. Used when the row/column grid is rebuilt.
    unsafe fn clear_progress_cells(&mut self, table: EltId) {
        let Some(&table_widget) = self.widgets.get(&table) else {
            return;
        };
        if table_widget.is_null() {
            return;
        }
        let cells: Vec<((usize, usize), *mut QProgressBar)> = self
            .progress_cells
            .iter()
            .filter(|((owner, _, _), _)| *owner == table)
            .map(|((_, row, column), bar)| ((*row, *column), *bar))
            .collect();
        for ((row, column), bar) in cells {
            if !bar.is_null() {
                // Hide first: clearing the cell widget can leave a ghost frame
                // painted until the viewport's next repaint.
                QWidget_hide(bar as *mut QWidget);
            }
            QTableWidget_setCellWidget(
                table_widget as *mut QTableWidget,
                row as c_int,
                column as c_int,
                std::ptr::null_mut(),
            );
        }
        self.progress_cells
            .retain(|(owner, _, _), _| *owner != table);
        let viewport = QAbstractScrollArea_viewport(table_widget as *const c_void);
        if !viewport.is_null() {
            QWidget_update(viewport);
        }
    }

    /// Attach one native child widget to a table cell, once the table has enough
    /// rows and columns to name it.
    fn attach_cell_widget(&mut self, table: EltId, child: EltId, _row: usize, _column: usize) {
        if self.kinds.get(&table) != Some(&WidgetKind::Table) {
            return;
        }
        let (Some(&table_widget), Some(&child_widget)) =
            (self.widgets.get(&table), self.widgets.get(&child))
        else {
            return;
        };
        if table_widget.is_null() || child_widget.is_null() {
            return;
        }
        let viewport = unsafe { QAbstractScrollArea_viewport(table_widget as *const c_void) };
        if viewport.is_null() {
            return;
        }
        // Keep cell widgets out of QAbstractItemView's index-widget machinery.
        // That machinery keeps an editor record for each cell widget and crashes
        // when a repeated row is destroyed and its table rebuilt on the next
        // layout timer. The table still owns the scroll/selection/header
        // behaviour; the cell widgets are ordinary children of its viewport,
        // positioned from the table's own row and column geometry.
        //
        // Label-backed cells stand in for QTableWidgetItem text, so inset their
        // contents the way QStyledItemDelegate draws an item's text. Other
        // widgets keep the full cell rect, just as setCellWidget gives them.
        unsafe {
            QWidget_setParent(child_widget as *mut QWidget, viewport as *mut QWidget);
            if matches!(
                self.kinds.get(&child),
                Some(WidgetKind::Text | WidgetKind::Image | WidgetKind::Hyperlink)
            ) {
                rsf_qt_set_cell_padding(child_widget);
            }
        }
        self.layout_table_cells(table);
    }

    fn layout_table_cells(&mut self, table: EltId) {
        let Some(&table_widget) = self.widgets.get(&table) else {
            return;
        };
        if table_widget.is_null() {
            return;
        }
        let viewport = unsafe { QAbstractScrollArea_viewport(table_widget as *const c_void) };
        if viewport.is_null() {
            return;
        }
        let table_ptr = table_widget as *const QTableWidget;
        let rows = unsafe { QTableWidget_rowCount(table_ptr) as usize };
        let columns = unsafe { QTableWidget_columnCount(table_ptr) as usize };
        let cells: Vec<(EltId, usize, usize)> = self
            .table_cells
            .iter()
            .filter(|(_, (owner, _, _))| *owner == table)
            .map(|(child, (_, row, column))| (*child, *row, *column))
            .collect();
        for (child, row, column) in cells {
            let Some(&child_widget) = self.widgets.get(&child) else {
                continue;
            };
            if child_widget.is_null() {
                continue;
            }
            if row >= rows || column >= columns {
                unsafe { QWidget_hide(child_widget as *mut QWidget) };
                continue;
            }
            let (x, y, w, h) = unsafe {
                (
                    QTableView_columnViewportPosition(table_ptr, column as c_int),
                    QTableView_rowViewportPosition(table_ptr, row as c_int),
                    QTableView_columnWidth(table_ptr, column as c_int).max(1),
                    QTableView_rowHeight(table_ptr, row as c_int).max(1),
                )
            };
            let rect = QRect {
                x1: x,
                y1: y,
                x2: x + w,
                y2: y + h,
            };
            unsafe {
                QWidget_setGeometry(child_widget as *mut QWidget, &rect);
                QWidget_show(child_widget as *mut QWidget);
            }
        }
    }

    /// Apply a table's `Rows` payload. When the row count is unchanged the
    /// existing items (and progress bars) are mutated in place, so a 1 Hz update
    /// neither resets the selection/scroll position nor flickers. A changed row
    /// count rebuilds the grid, which necessarily drops that state; the caller's
    /// last selection is repainted afterwards.
    unsafe fn update_table_rows(&mut self, id: EltId, rows: &[Vec<String>]) {
        let Some(&widget) = self.widgets.get(&id) else {
            return;
        };
        let table = widget as *mut QTableWidget;
        let old_rows = QTableWidget_rowCount(table) as usize;
        let resized = old_rows != rows.len();
        let was_suppressed = self.suppress_echo;
        self.suppress_echo = true;

        if resized {
            self.clear_progress_cells(id);
            self.detach_cells(id);
            QTableWidget_clearContents(table);
            QTableWidget_setRowCount(table, rows.len() as c_int);
            let viewport = QAbstractScrollArea_viewport(table as *const c_void);
            if !viewport.is_null() {
                QWidget_update(viewport);
            }
        }

        let specs = self.column_specs.get(&id).cloned().unwrap_or_default();
        let default_row_height = self.table_row_heights.get(&id).copied();
        for (r, row) in rows.iter().enumerate() {
            let mut row_height = None;
            for (c, raw) in row.iter().enumerate() {
                let markup = parse_cell_markup(raw);
                if markup.rowheight.is_some() {
                    row_height = markup.rowheight;
                }
                let key = (id, r, c);
                if let Some(progress) = markup.progress {
                    if let Some(&bar) = self.progress_cells.get(&key) {
                        apply_progress_value(bar, progress);
                        QWidget_setEnabled(bar as *mut QWidget, !markup.disabled);
                    } else {
                        let taken = QTableWidget_takeItem(table, r as c_int, c as c_int);
                        if !taken.is_null() {
                            QTableWidgetItem_destroy(taken);
                            cpp_operator_delete(taken as *mut u8);
                        }
                        let bar = self.alloc_child::<QProgressBar>();
                        QProgressBar_init(bar, widget as *mut QWidget);
                        QProgressBar_setRange(bar, 0, 1000);
                        QProgressBar_setTextVisible(bar, true);
                        apply_progress_value(bar, progress);
                        QWidget_setEnabled(bar as *mut QWidget, !markup.disabled);
                        // Clicks belong to the row, not the bar.
                        QWidget_setAttribute(bar as *mut QWidget, 51, true);
                        QTableWidget_setCellWidget(
                            table,
                            r as c_int,
                            c as c_int,
                            bar as *mut QWidget,
                        );
                        self.progress_cells.insert(key, bar);
                    }
                    continue;
                }

                if self.progress_cells.remove(&key).is_some() {
                    QTableWidget_setCellWidget(table, r as c_int, c as c_int, std::ptr::null_mut());
                }

                let item = QTableWidget_item(table, r as c_int, c as c_int);
                if item.is_null() {
                    let fresh = self.alloc_child::<QTableWidgetItem>();
                    let qs = QString::from_str(&markup.text);
                    QTableWidgetItem_init(fresh, &qs, 0);
                    QTableWidget_setItem(table, r as c_int, c as c_int, fresh);
                } else {
                    set_item_text(item, &markup.text);
                }
                // A freshly created item is a local we already own; re-read so
                // both paths apply the same decorations.
                let item = QTableWidget_item(table, r as c_int, c as c_int);
                if item.is_null() {
                    continue;
                }
                let align = markup
                    .align
                    .or_else(|| specs.get(c).map(|spec| spec.align))
                    .unwrap_or(ALIGN_LEFT);
                apply_item_alignment(item, align);
                if let Some(name) = &markup.icon {
                    let mut icon = self.make_icon(name);
                    set_item_icon(item, &icon);
                    QIcon_destroy(&mut icon as *mut QIcon);
                } else {
                    clear_item_data(item, ROLE_DECORATION);
                }
                if let Some(fg) = markup.fg {
                    set_item_brush(item, ROLE_FOREGROUND, fg);
                } else {
                    // A reused item must not keep the white brush from when it
                    // was the selected sidebar row.
                    clear_item_data(item, ROLE_FOREGROUND);
                }
                if let Some(bg) = markup.bg {
                    set_item_brush(item, ROLE_BACKGROUND, bg);
                } else {
                    clear_item_data(item, ROLE_BACKGROUND);
                }
                if markup.bold {
                    set_item_bold(item);
                } else {
                    clear_item_data(item, ROLE_FONT);
                }
            }
            if let Some(row_height) = row_height.or(default_row_height) {
                QTableWidget_setRowHeight(table, r as c_int, row_height);
                if row_height != default_row_height.unwrap_or(row_height) {
                    self.row_height_overrides.insert((id, r), row_height);
                } else {
                    self.row_height_overrides.remove(&(id, r));
                }
            }
        }

        if resized {
            if let Some(selected) = self.selections.get(&id).cloned() {
                paint_selection(table, &selected);
            }
        }
        self.reattach_cells(id);
        self.suppress_echo = was_suppressed;
    }

    fn reattach_cells(&mut self, table: EltId) {
        self.layout_table_cells(table);
    }

    fn detach_cells(&mut self, table: EltId) {
        let cells: Vec<EltId> = self
            .table_cells
            .iter()
            .filter(|(_, (owner, _, _))| *owner == table)
            .map(|(child, _)| *child)
            .collect();
        for child in cells {
            if let Some(&child_widget) = self.widgets.get(&child) {
                if !child_widget.is_null() {
                    unsafe { QWidget_hide(child_widget as *mut QWidget) };
                }
            }
        }
    }

    /// Re-run the layout whenever this window's client area changes size, the
    /// way a Qt layout follows its window. Watched per window — the geometry we
    /// push back cannot feed another resize — and per table viewport, which is
    /// answered in the filter itself rather than reported as an event.
    fn watch_resizes(&mut self, window: *mut c_void) {
        let filter = match &self.resize_filter {
            Some(f) => f.as_ptr(),
            None => {
                let self_ptr: *mut Qt5Backend = self;
                let Some(f) = (unsafe {
                    make_event_filter(move |watched, event_type, _event| {
                        if event_type == QEVENT_USER as u16 {
                            let backend = &mut *self_ptr;
                            if backend.wake_state.pending.swap(false, Ordering::SeqCst) {
                                if let Some(rid) = backend.root_id {
                                    backend.fire_event(rid, Event::Tick);
                                }
                            }
                            return false;
                        }
                        if event_type != QT_EVENT_RESIZE {
                            return false;
                        }
                        let backend = &mut *self_ptr;
                        // A table's viewport rather than a window: the vertical
                        // scrollbar has just come or gone and the width the columns
                        // divide with it. This is the only moment that width is
                        // knowable — a refill only *schedules* the scrollbar, so the
                        // viewport read from the `Rows` message is still the old one.
                        // Answered here and not fired as an event: no view can see a
                        // column width, and re-entering the update pass for one would
                        // run a whole layout on every scrollbar.
                        if let Some(&(_, id)) =
                            backend.table_viewports.iter().find(|&&(w, _)| w == watched)
                        {
                            backend.refit_columns(id);
                            backend.layout_table_cells(id);
                            return false;
                        }
                        // Report it against the window that was resized, so the
                        // right view re-lays out.
                        let id = backend
                            .widgets
                            .iter()
                            .find(|(_, &w)| w == watched)
                            .map(|(&id, _)| id);
                        if let Some(id) = id {
                            backend.fire_event(id, Event::Resized);
                        }
                        false
                    })
                }) else {
                    // No eventFilter slot found: windows simply do not report
                    // resizes, and the layout keeps the size it was given.
                    return;
                };
                let ptr = f.as_ptr();
                self.resize_filter = Some(f);
                ptr
            }
        };
        unsafe { install_event_filter(window, filter) };
    }

    fn native_parent(&self, _parent: Option<EltId>) -> *mut QWidget {
        // Flat hierarchy: all widgets are direct children of the innermost
        // window — the central widget, or the dialog on top of the stack.
        match self.window_stack.last() {
            Some(entry) => entry.widget,
            None => self.central as *mut QWidget,
        }
    }

    /// Focus the widget named by the latest pending `focus` request when its
    /// native widget exists. Returns whether a request was applied.
    fn apply_pending_focus(&mut self) -> bool {
        let Some(id) = self.pending_focus.take() else {
            return false;
        };
        if let Some(&widget) = self.widgets.get(&id) {
            if !widget.is_null() {
                unsafe { QWidget_setFocus(widget as *mut QWidget, QT_FOCUS_REASON_OTHER) };
                return true;
            }
        }
        false
    }

    fn fm(&self) -> *const QFontMetrics {
        self.font_metrics as *const QFontMetrics
    }

    /// Decode PNG bytes held in memory. Returns `None` for empty bytes or a
    /// null decode; the caller then returns an empty QIcon. The QImage and
    /// QPixmap are temporaries; QIcon copies the pixmap data it needs.
    unsafe fn make_icon_from_png(&self, bytes: &[u8]) -> Option<QIcon> {
        if bytes.is_empty() || bytes.len() > c_int::MAX as usize {
            return None;
        }
        let mut image = MaybeUninit::<QImage>::uninit();
        QImage_fromData(
            image.as_mut_ptr(),
            bytes.as_ptr(),
            bytes.len() as c_int,
            std::ptr::null(),
        );
        let mut image = image.assume_init();

        let mut pixmap = MaybeUninit::<QPixmap>::uninit();
        QPixmap_fromImage(pixmap.as_mut_ptr(), &image, 0);
        let mut pixmap = pixmap.assume_init();

        let mut icon = MaybeUninit::<QIcon>::uninit();
        QIcon_init(icon.as_mut_ptr(), &pixmap);
        let mut icon = icon.assume_init();

        QPixmap_destroy(&mut pixmap);
        QImage_destroy(&mut image);
        if QIcon_isNull(&icon) {
            QIcon_destroy(&mut icon);
            None
        } else {
            Some(icon)
        }
    }

    /// An icon decoded from the embedded table, or an empty QIcon when the
    /// name is absent or its bytes do not decode. The caller owns the result
    /// and destroys it after Qt has copied it into the target widget.
    unsafe fn make_icon(&self, name: &str) -> QIcon {
        if let Some(bytes) = crate::icon::icon_bytes(name) {
            if let Some(icon) = self.make_icon_from_png(bytes) {
                return icon;
            }
        }
        let mut icon = MaybeUninit::<QIcon>::uninit();
        QIcon_initEmpty(icon.as_mut_ptr());
        icon.assume_init()
    }

    unsafe fn create_widget(&mut self, id: EltId, parent: Option<EltId>, kind: WidgetKind) {
        if kind == WidgetKind::Window {
            widgets::create_window(self, id);
            return;
        }

        let self_ptr: *mut Qt5Backend = self;
        let native_parent = self.native_parent(parent);

        let widget = widgets::create(self, self_ptr, id, native_parent, kind);

        self.widgets.insert(id, widget);
        self.kinds.insert(id, kind);

        // A QSplitter does not adopt widgets just because they were parented to
        // it; `addWidget` is what inserts a native pane. Do that for every
        // direct logical child, including a nested splitter.
        if let Some(parent) = parent {
            if self.kinds.get(&parent) == Some(&WidgetKind::Splitter) {
                if let (Some(&splitter), Some(&child)) =
                    (self.widgets.get(&parent), self.widgets.get(&id))
                {
                    widgets::splitter::add_child(splitter, child);
                }
            }
        }
    }

    unsafe fn apply_prop(&mut self, id: EltId, kind: PropKind, value: PropValue) {
        let Some(&widget_kind) = self.kinds.get(&id) else {
            return;
        };
        let Some(&widget) = self.widgets.get(&id) else {
            return;
        };

        // Each new widget owns the props whose meaning is specific to it. A
        // module returns `true` once it has consumed the message; the shared
        // match below then only has to cover the vocabulary that predates them.
        let handled = match widget_kind {
            WidgetKind::Splitter => widgets::splitter::apply(self, id, widget, kind, &value),
            WidgetKind::Tree => widgets::tree::apply(self, id, widget, kind, &value),
            WidgetKind::Image => widgets::image::apply(self, id, widget, kind, &value),
            WidgetKind::RichTextArea => {
                widgets::rich_text_area::apply(self, id, widget, kind, &value)
            }
            WidgetKind::DoubleSpinBox => {
                widgets::double_spin_box::apply(self, id, widget, kind, &value)
            }
            WidgetKind::ScrollBar => widgets::scroll_bar::apply(self, id, widget, kind, &value),
            WidgetKind::TimePicker => widgets::time_picker::apply(self, id, widget, kind, &value),
            _ => false,
        };
        if handled {
            return;
        }

        match (kind, value) {
            (PropKind::Text, PropValue::Text(s)) => {
                // Writing the same text back into an editor would move the
                // caret to the end mid-typing, so skip a no-op update.
                let unchanged = self.texts.get(&id) == Some(&s);
                self.texts.insert(id, s.clone());
                if unchanged && matches!(widget_kind, WidgetKind::TextField | WidgetKind::TextArea)
                {
                    return;
                }
                match widget_kind {
                    WidgetKind::Button | WidgetKind::RadioButton => {
                        let qs = QString::from_str(&s);
                        QAbstractButton_setText(widget as *mut QPushButton, &qs);
                    }
                    WidgetKind::CheckBox => {
                        let qs = QString::from_str(&s);
                        QAbstractButton_setText(widget as *mut QPushButton, &qs);
                    }
                    WidgetKind::Text | WidgetKind::Image => {
                        let qs = QString::from_str(&s);
                        QLabel_setText(widget as *mut QLabel, &qs);
                    }
                    WidgetKind::Hyperlink => {
                        self.update_hyperlink(id, widget);
                    }
                    WidgetKind::TextField => {
                        let qs = QString::from_str(&s);
                        self.suppress_echo = true;
                        QLineEdit_setText(widget as *mut QLineEdit, &qs);
                        // Restated, not merely applied once: the write above has just
                        // dropped whatever was selected, and for a field declared
                        // `selrange=` this is the first text there has ever been to
                        // select. The no-op return above means an unchanged text never
                        // gets here, so nothing is reselected under a typing user.
                        if let Some(&range) = self.sel_ranges.get(&id) {
                            apply_sel_range(widget as *mut QLineEdit, range, &s);
                        }
                        self.suppress_echo = false;
                    }
                    WidgetKind::TextArea => {
                        let qs = QString::from_str(&s);
                        self.suppress_echo = true;
                        QPlainTextEdit_setPlainText(widget as *mut QPlainTextEdit, &qs);
                        self.suppress_echo = false;
                    }
                    WidgetKind::ComboBox => {
                        let opts = self.combo_options.get(&id).cloned().unwrap_or_default();
                        if let Some(pos) = opts.iter().position(|o| o == &s) {
                            self.suppress_echo = true;
                            QComboBox_setCurrentIndex(widget as *mut QComboBox, pos as c_int);
                            self.suppress_echo = false;
                        }
                    }
                    _ => {}
                }
            }
            (PropKind::Href, PropValue::Text(url)) => {
                if widget_kind == WidgetKind::Hyperlink {
                    self.hrefs.insert(id, url);
                    self.update_hyperlink(id, widget);
                }
            }
            (PropKind::Title, PropValue::Text(s)) => match widget_kind {
                WidgetKind::Window => {
                    let qs = QString::from_str(&s);
                    // The main window's node maps to the central widget, whose
                    // title belongs to the QMainWindow around it; a dialog owns
                    // its own title bar.
                    let target = if widget == self.central {
                        self.main_window as *mut QWidget
                    } else {
                        widget as *mut QWidget
                    };
                    QWidget_setWindowTitle(target, &qs);
                }
                WidgetKind::GroupBox => {
                    let qs = QString::from_str(&s);
                    QGroupBox_setTitle(widget as *mut QGroupBox, &qs);
                }
                _ => {}
            },
            (PropKind::Placeholder, PropValue::Text(s)) => match widget_kind {
                WidgetKind::TextField => {
                    let qs = QString::from_str(&s);
                    QLineEdit_setPlaceholderText(widget as *mut QLineEdit, &qs);
                }
                WidgetKind::TextArea => {
                    let qs = QString::from_str(&s);
                    QPlainTextEdit_setPlaceholderText(widget as *mut QPlainTextEdit, &qs);
                }
                _ => {}
            },
            (PropKind::Enabled, PropValue::Bool(enabled)) => {
                QWidget_setEnabled(widget as *mut QWidget, enabled);
            }
            (PropKind::Visible, PropValue::Bool(b)) => {
                if b {
                    QWidget_show(widget as *mut QWidget);
                } else {
                    QWidget_hide(widget as *mut QWidget);
                }
            }
            (PropKind::Checked, PropValue::Bool(b)) => {
                if matches!(widget_kind, WidgetKind::CheckBox | WidgetKind::RadioButton) {
                    self.suppress_echo = true;
                    QAbstractButton_setChecked(widget as *mut c_void, b);
                    self.suppress_echo = false;
                }
            }
            (PropKind::MinimumSize, PropValue::Rect(r)) => {
                if widget_kind == WidgetKind::Window {
                    let target = if widget == self.central {
                        self.main_window
                    } else {
                        widget
                    };
                    if !target.is_null() {
                        QWidget_setMinimumSize(target as *mut QWidget, r.width, r.height);
                    }
                }
            }
            (PropKind::Geometry, PropValue::Rect(r)) => {
                if widget_kind == WidgetKind::Window {
                    if widget == self.central {
                        // Main window: applied by `run_event_loop` before show().
                        self.window_size = Some((r.width, r.height));
                    } else {
                        // Dialog: size only — Qt positions it over its parent.
                        let sz = QSize {
                            w: r.width,
                            h: r.height,
                        };
                        QWidget_resize(widget as *mut QWidget, &sz);
                    }
                } else {
                    let qr = to_qrect(r);
                    QWidget_setGeometry(widget as *mut QWidget, &qr);
                    // A table just given a new width owes its columns a new division
                    // of it. Resizing the table resizes its viewport, so the watch on
                    // that would come to the same answer a moment later; this is the
                    // belt to it, and the only trigger left if the event filter found
                    // no slot to install into. Setting section widths resizes no
                    // widget, so neither path can come back around as another
                    // geometry.
                    if widget_kind == WidgetKind::Table {
                        self.refit_columns(id);
                    }
                }
            }
            (PropKind::Default, PropValue::Bool(b)) => {
                if widget_kind == WidgetKind::Button {
                    QPushButton_setDefault(widget as *mut QPushButton, b);
                }
            }
            (PropKind::Focus, PropValue::Bool(focused)) => {
                if !matches!(
                    widget_kind,
                    WidgetKind::Window | WidgetKind::Container | WidgetKind::Spacer
                ) {
                    if focused {
                        if QWidget_isVisibleTo(widget as *const QWidget, std::ptr::null()) {
                            QWidget_setFocus(widget as *mut QWidget, QT_FOCUS_REASON_OTHER);
                        } else {
                            self.pending_focus = Some(id);
                        }
                    } else if self.pending_focus == Some(id) {
                        self.pending_focus = None;
                    }
                }
            }
            (PropKind::ShowGrid, PropValue::Bool(show)) => {
                if widget_kind == WidgetKind::Table {
                    QTableView_setShowGrid(widget as *mut QTableWidget, show);
                }
            }
            (PropKind::WordWrap, PropValue::Bool(wrap)) => {
                if widget_kind == WidgetKind::Table {
                    QTableView_setWordWrap(widget as *mut QTableWidget, wrap);
                }
            }
            (PropKind::Header, PropValue::Bool(show)) => {
                if widget_kind == WidgetKind::Table {
                    let header = QTableView_horizontalHeader(widget as *const QTableWidget);
                    if header.is_null() {
                        return;
                    }
                    if show {
                        QWidget_show(header as *mut QWidget);
                    } else {
                        QWidget_hide(header as *mut QWidget);
                    }
                }
            }
            (PropKind::RowHeight, PropValue::Int(height)) => {
                if widget_kind == WidgetKind::Table {
                    let height = height.clamp(0, i32::MAX as i64) as c_int;
                    self.table_row_heights.insert(id, height);
                    let table = widget as *mut QTableWidget;
                    let header = QTableView_verticalHeader(table as *const QTableWidget);
                    if !header.is_null() {
                        // Only a table that explicitly asks for a row height may
                        // go below the style's ~19px section minimum.
                        QHeaderView_setMinimumSectionSize(header, 12);
                        QHeaderView_setDefaultSectionSize(header, height);
                    }
                    // Rows already built get the same treatment; per-row markup
                    // still wins.
                    let rows = QTableWidget_rowCount(table);
                    for row in 0..rows {
                        let row_height = self
                            .row_height_overrides
                            .get(&(id, row as usize))
                            .copied()
                            .unwrap_or(height);
                        QTableWidget_setRowHeight(table, row, row_height);
                    }
                    self.layout_table_cells(id);
                }
            }
            (PropKind::NoSelection, PropValue::Bool(no_selection)) => {
                if widget_kind == WidgetKind::Table {
                    QAbstractItemView_setSelectionMode(
                        widget as *mut c_void,
                        if no_selection { 0 } else { 1 },
                    );
                }
            }
            (PropKind::ScrollBar, PropValue::Bool(show)) => {
                if widget_kind == WidgetKind::Table {
                    // AsNeeded (0) is Qt's default; AlwaysOff (1) hides it.
                    QAbstractScrollArea_setVerticalScrollBarPolicy(
                        widget as *mut c_void,
                        if show { 0 } else { 1 },
                    );
                    // The viewport just changed width, which the columns divide.
                    self.refit_columns(id);
                }
            }
            (PropKind::Progress, PropValue::Int(v)) => {
                if widget_kind == WidgetKind::ProgressBar {
                    let (lo, hi) = self.ranges.get(&id).copied().unwrap_or((0, 100));
                    QProgressBar_setValue(
                        widget as *mut QProgressBar,
                        v.clamp(lo as i64, hi as i64) as c_int,
                    );
                }
            }
            (PropKind::TextVisible, PropValue::Bool(visible)) => {
                if widget_kind == WidgetKind::ProgressBar {
                    QProgressBar_setTextVisible(widget as *mut QProgressBar, visible);
                }
            }
            (PropKind::Tooltip, PropValue::Text(text)) => {
                let qs = QString::from_str(&text);
                QWidget_setToolTip(widget as *mut QWidget, &qs);
            }
            (PropKind::Align, PropValue::Text(align)) => {
                if matches!(
                    widget_kind,
                    WidgetKind::Text | WidgetKind::Image | WidgetKind::Hyperlink
                ) {
                    QLabel_setAlignment(widget as *mut QLabel, parse_alignment(Some(&align)));
                }
            }
            (PropKind::Options, PropValue::Options(opts)) => {
                if widget_kind == WidgetKind::ComboBox {
                    self.combo_options.insert(id, opts.clone());
                    let combo = widget as *mut QComboBox;
                    let icon_buf = [0u8; 8];
                    let variant_buf = [0u8; 16];
                    // Inserting the first item makes it current, which emits
                    // currentIndexChanged — not a user selection.
                    self.suppress_echo = true;
                    for (i, opt) in opts.iter().enumerate() {
                        let qs = QString::from_str(opt);
                        QComboBox_insertItem(
                            combo,
                            i as c_int,
                            icon_buf.as_ptr(),
                            &qs,
                            variant_buf.as_ptr(),
                        );
                    }
                    self.suppress_echo = false;
                } else if widget_kind == WidgetKind::ListBox {
                    let list = widget as *mut QListWidget;
                    self.suppress_echo = true;
                    QListWidget_clear(list);
                    for opt in &opts {
                        let qs = QString::from_str(opt);
                        QListWidget_insertItem(list, -1, &qs);
                    }
                    self.suppress_echo = false;
                }
            }
            (PropKind::Tabs, PropValue::Options(tabs)) => {
                if widget_kind == WidgetKind::TabBar {
                    let tabbar = widget as *mut QTabBar;
                    // The first addTab makes it current — currentChanged here
                    // is not a user switching tabs.
                    self.suppress_echo = true;
                    for tab in &tabs {
                        let qs = QString::from_str(tab);
                        QTabBar_addTab(tabbar, &qs);
                    }
                    if let Some(&index) = self.tab_selected.get(&id) {
                        QTabBar_setCurrentIndex(tabbar, index);
                    }
                    self.suppress_echo = false;
                }
            }
            (PropKind::SelectedIndex, PropValue::Int(index)) => {
                if widget_kind == WidgetKind::TabBar {
                    let index = index as c_int;
                    self.tab_selected.insert(id, index);
                    self.suppress_echo = true;
                    QTabBar_setCurrentIndex(widget as *mut QTabBar, index);
                    self.suppress_echo = false;
                }
            }
            // A table's columns travel under the same message as a tab bar's labels,
            // but carry a `[name, weight]` pair each rather than a bare name — the
            // weight is the column's share of the width and has nowhere else to ride.
            (PropKind::Tabs, PropValue::Rows(columns)) => {
                if widget_kind == WidgetKind::Table {
                    self.clear_progress_cells(id);
                    self.detach_cells(id);
                    let table = widget as *mut QTableWidget;
                    QTableWidget_setColumnCount(table, columns.len() as c_int);
                    let mut specs = Vec::with_capacity(columns.len());
                    for (i, col) in columns.iter().enumerate() {
                        let item = self.alloc_child::<QTableWidgetItem>();
                        let qs = QString::from_str(col.first().map_or("", String::as_str));
                        QTableWidgetItem_init(item, &qs, 0);
                        let spec = ColumnSpec {
                            weight: col.get(1).and_then(|w| w.trim().parse().ok()).unwrap_or(1),
                            width: col
                                .get(2)
                                .and_then(|w| w.trim().parse().ok())
                                .filter(|w| *w > 0)
                                .unwrap_or(0),
                            align: parse_alignment(col.get(3).map(String::as_str)),
                        };
                        apply_item_alignment(item, spec.align);
                        QTableWidget_setHorizontalHeaderItem(table, i as c_int, item);
                        specs.push(spec);
                    }
                    self.column_specs.insert(id, specs);
                    self.refit_columns(id);
                    self.reattach_cells(id);
                }
            }
            (PropKind::Rows, PropValue::Rows(rows)) => {
                if widget_kind == WidgetKind::Table {
                    self.update_table_rows(id, &rows);
                }
            }
            (PropKind::Value, PropValue::Int(v)) => match widget_kind {
                WidgetKind::Slider => {
                    self.suppress_echo = true;
                    QAbstractSlider_setValue(widget as *mut QSlider, v as c_int);
                    self.suppress_echo = false;
                }
                WidgetKind::SpinBox => {
                    self.suppress_echo = true;
                    QSpinBox_setValue(widget as *mut QSpinBox, v as c_int);
                    self.suppress_echo = false;
                }
                _ => {}
            },
            (PropKind::Min, PropValue::Int(v)) => {
                let entry = self.ranges.entry(id).or_insert((0, 100));
                entry.0 = v as c_int;
                let (lo, hi) = *entry;
                apply_range(widget, widget_kind, lo, hi);
            }
            (PropKind::Max, PropValue::Int(v)) => {
                let entry = self.ranges.entry(id).or_insert((0, 100));
                entry.1 = v as c_int;
                let (lo, hi) = *entry;
                apply_range(widget, widget_kind, lo, hi);
            }
            (PropKind::Spacing, _) => {
                // Layout spacing handled by tree layer's layout engine
            }
            (PropKind::Password, PropValue::Bool(b)) => {
                if widget_kind == WidgetKind::TextField {
                    QLineEdit_setEchoMode(widget as *mut QLineEdit, if b { 2 } else { 0 });
                }
            }
            (PropKind::Icon, PropValue::Text(name)) => {
                if matches!(
                    widget_kind,
                    WidgetKind::Button | WidgetKind::CheckBox | WidgetKind::RadioButton
                ) {
                    let mut icon = self.make_icon(&name);
                    QAbstractButton_setIcon(widget as *mut QPushButton, &icon);
                    QIcon_destroy(&mut icon as *mut QIcon);
                }
            }
            (PropKind::Flat, PropValue::Bool(flat)) => {
                if widget_kind == WidgetKind::Button {
                    QPushButton_setFlat(widget as *mut QPushButton, flat);
                }
            }
            (PropKind::IconSize, PropValue::Int(size)) => {
                if matches!(
                    widget_kind,
                    WidgetKind::Button | WidgetKind::CheckBox | WidgetKind::RadioButton
                ) {
                    let size = QSize {
                        w: size.clamp(0, i32::MAX as i64) as c_int,
                        h: size.clamp(0, i32::MAX as i64) as c_int,
                    };
                    QAbstractButton_setIconSize(widget as *mut c_void, &size);
                }
            }
            (PropKind::Down, PropValue::Bool(down)) => {
                if widget_kind == WidgetKind::Button {
                    QAbstractButton_setDown(widget as *mut c_void, down);
                }
            }
            (PropKind::LeadingIcon, PropValue::Text(name)) => {
                if widget_kind == WidgetKind::TextField {
                    // One action per field: `addAction` appends, and a repeated
                    // `leadingicon=` would otherwise add a second magnifier.
                    if self.leading_icons.insert(id) {
                        let action = self.alloc_child::<QAction>();
                        QAction_init(action, widget as *mut c_void);
                        let mut icon = self.make_icon(&name);
                        QAction_setIcon(action, &icon);
                        QIcon_destroy(&mut icon as *mut QIcon);
                        QLineEdit_addAction(widget as *mut QLineEdit, action, 0);
                    }
                }
            }
            // No widget-kind check: a color message only ever arrives for a
            // widget whose struct declares the attributes, so that list lives in
            // one place and rustc keeps it honest.
            (PropKind::FgColor, PropValue::Color(c)) | (PropKind::BgColor, PropValue::Color(c)) => {
                // Both colors live in one palette, so applying either needs the
                // other: what is remembered here is what the widget is still
                // meant to be wearing.
                let pair = self.colors.entry(id).or_default();
                if kind == PropKind::FgColor {
                    pair.0 = c
                } else {
                    pair.1 = c
                }
                let (fg, bg) = *pair;
                if matches!(widget_kind, WidgetKind::Text | WidgetKind::Image) {
                    QWidget_setAutoFillBackground(
                        widget as *mut QWidget,
                        bg != crate::types::Color::Inherit,
                    );
                }
                apply_widget_colors(widget, fg, bg);
                if widget_kind == WidgetKind::Hyperlink {
                    self.update_hyperlink(id, widget);
                }
            }
            (PropKind::Selection, PropValue::Selection(rows)) => {
                if widget_kind == WidgetKind::Table {
                    let table = widget as *mut QTableWidget;
                    // Remembered as well as painted: the next refill drops what is
                    // painted, and the model will not repeat itself over rows it has
                    // already asked for.
                    self.suppress_echo = true;
                    paint_selection(table, &rows);
                    self.suppress_echo = false;
                    self.selections.insert(id, rows);
                }
            }
            (PropKind::SelRange, PropValue::SelRange(range)) => {
                if widget_kind == WidgetKind::TextField {
                    self.sel_ranges.insert(id, range);
                    // Against the text this port last sent, which is the text the
                    // field is holding: a range is in characters, and Qt counts the
                    // UTF-16 units they take.
                    let text = self.texts.get(&id).cloned().unwrap_or_default();
                    apply_sel_range(widget as *mut QLineEdit, range, &text);
                }
            }
            (PropKind::SortCol, _) | (PropKind::SortAsc, _) => {
                // No native application for these props in this minimal port.
            }
            (PropKind::Canvas, PropValue::Canvas(w, h, commands)) => {
                if widget_kind == WidgetKind::SelfDrawn {
                    self.canvases.insert(id, (w, h, commands));
                    QWidget_update(widget as *mut QWidget);
                }
            }
            _ => {}
        }
    }
}

impl Qt5Backend {
    unsafe fn paint_self_drawn(&self, id: EltId, widget: *mut c_void) {
        let Some((w, h, commands)) = self.canvases.get(&id) else {
            return;
        };
        let painter_layout = layout_for::<QPainter>();
        let painter = std::alloc::alloc_zeroed(painter_layout) as *mut QPainter;
        QPainter_init(painter);
        // QPaintDevice is a secondary base of QWidget; QPainter::begin takes the
        // QPaintDevice subobject, not the QWidget pointer.
        let paint_device = (widget as *mut u8).add(OFFSET_QWIDGET_QPAINTDEVICE) as *mut c_void;
        if !QPainter_begin(painter, paint_device) {
            QPainter_destroy(painter);
            std::alloc::dealloc(painter as *mut u8, painter_layout);
            return;
        }
        let theme = crate::theme::cached_shared();
        draw_canvas(painter, *w, *h, commands, theme.as_ref());
        QPainter_end(painter);
        QPainter_destroy(painter);
        std::alloc::dealloc(painter as *mut u8, painter_layout);
    }
}

/// Build a QFont from the canvas font description. The caller owns the value
/// and must destroy it with `QFont_destroy`.
fn qt_fixed_family() -> Option<&'static str> {
    static FAMILY: OnceLock<Option<String>> = OnceLock::new();
    FAMILY
        .get_or_init(|| unsafe { qt_theme_font(true) }.map(|font| font.family))
        .as_deref()
}

unsafe fn canvas_qfont(font: &crate::canvas::FontSpec) -> QFont {
    let mut qfont = MaybeUninit::<QFont>::uninit();
    QFont_init(qfont.as_mut_ptr());
    let mut qfont = qfont.assume_init();
    if font.family.eq_ignore_ascii_case("monospace") {
        // Resolve the generic family through Qt's own fixed-pitch lookup
        // instead of asking fontconfig for a literal "monospace" family.
        if let Some(family) = qt_fixed_family() {
            let family = QString::from_str(family);
            QFont_setFamily(&mut qfont, &family);
        }
        QFont_setStyleHint(&mut qfont, 7 /* QFont::Monospace */, 1 /* PreferDefault */);
        QFont_setFixedPitch(&mut qfont, true);
    } else if !font.family.is_empty()
        && !font.family.eq_ignore_ascii_case("sans-serif")
        && !font.family.eq_ignore_ascii_case("system-ui")
    {
        let family = QString::from_str(&font.family);
        QFont_setFamily(&mut qfont, &family);
    }
    if font.size > 0 {
        QFont_setPixelSize(&mut qfont, font.size);
    }
    if font.bold {
        QFont_setWeight(&mut qfont, QFONT_WEIGHT_BOLD);
    }
    if font.italic {
        QFont_setStyle(&mut qfont, 1);
    }
    if font.underline {
        QFont_setUnderline(&mut qfont, true);
    }
    qfont
}

/// Query real Qt metrics for a canvas font.
unsafe fn canvas_font_metrics(font: &crate::canvas::FontSpec) -> crate::canvas::FontMetrics {
    let qfont = canvas_qfont(font);
    let fm_layout = layout_for::<QFontMetrics>();
    let fm = std::alloc::alloc_zeroed(fm_layout) as *mut QFontMetrics;
    QFontMetrics_init(fm, &qfont);
    let height = QFontMetrics_height(fm);
    let ascent = QFontMetrics_ascent(fm);
    let descent = QFontMetrics_descent(fm);
    QFontMetrics_destroy(fm);
    std::alloc::dealloc(fm as *mut u8, fm_layout);
    let mut qfont = qfont;
    QFont_destroy(&mut qfont);
    crate::canvas::FontMetrics {
        height: height.max(ascent + descent),
        ascent,
        descent,
    }
}

unsafe fn canvas_measure_text(font: &crate::canvas::FontSpec, text: &str) -> (i32, i32) {
    let qfont = canvas_qfont(font);
    let fm_layout = layout_for::<QFontMetrics>();
    let fm = std::alloc::alloc_zeroed(fm_layout) as *mut QFontMetrics;
    QFontMetrics_init(fm, &qfont);
    let qs = QString::from_str(text);
    let width = QFontMetrics_horizontalAdvance(fm, &qs, -1);
    let height = QFontMetrics_height(fm);
    QFontMetrics_destroy(fm);
    std::alloc::dealloc(fm as *mut u8, fm_layout);
    let mut qfont = qfont;
    QFont_destroy(&mut qfont);
    (width, height)
}

unsafe fn qt_theme_color(widget: *const c_void, role: c_int) -> Option<Color> {
    let (mut r, mut g, mut b) = (0i32, 0i32, 0i32);
    if rsf_qt_theme_color(widget, role, &mut r, &mut g, &mut b) == 1 {
        Some(Color::Custom(
            r.clamp(0, 255) as u8,
            g.clamp(0, 255) as u8,
            b.clamp(0, 255) as u8,
        ))
    } else {
        None
    }
}

unsafe fn qt_theme_font(fixed: bool) -> Option<crate::canvas::FontSpec> {
    const CAP: usize = 512;
    let mut buf = [0u8; CAP];
    let mut pixel_size = 0i32;
    let n = rsf_qt_theme_font(
        fixed as c_int,
        buf.as_mut_ptr() as *mut c_char,
        CAP as c_int,
        &mut pixel_size,
    );
    if n <= 0 || n as usize >= CAP {
        return None;
    }
    let family = String::from_utf8_lossy(&buf[..n as usize]).into_owned();
    if family.is_empty() {
        return None;
    }
    Some(crate::canvas::FontSpec {
        family,
        size: if pixel_size > 0 { pixel_size } else { 13 },
        bold: false,
        italic: false,
        underline: false,
    })
}

fn qt_measure_text(font: &crate::canvas::FontSpec, text: &str) -> (i32, i32) {
    unsafe { canvas_measure_text(font, text) }
}

fn qt_font_metrics(font: &crate::canvas::FontSpec) -> crate::canvas::FontMetrics {
    unsafe { canvas_font_metrics(font) }
}

fn current_platform_theme() -> crate::theme::Theme {
    unsafe {
        let background = qt_theme_color(std::ptr::null(), 10 /* QPalette::Window */)
            .unwrap_or(crate::theme::Palette::light().background);
        let dark = crate::theme::is_dark_color(background);
        let mut theme = if dark {
            crate::theme::Theme::dark()
        } else {
            crate::theme::Theme::light()
        };
        if let Some(c) = qt_theme_color(std::ptr::null(), 10 /* Window */) {
            theme.palette.background = c;
        }
        if let Some(c) = qt_theme_color(std::ptr::null(), 0 /* WindowText */) {
            theme.palette.foreground = c;
        }
        if let Some(c) = qt_theme_color(std::ptr::null(), 9 /* Base */) {
            theme.palette.surface = c;
        }
        if let Some(c) = qt_theme_color(std::ptr::null(), 5 /* Mid */) {
            theme.palette.border = c;
        } else {
            theme.palette.border = crate::theme::blend(
                theme.palette.foreground,
                theme.palette.background,
                0.2,
            );
        }
        theme.palette.muted_foreground = crate::theme::blend(
            theme.palette.foreground,
            theme.palette.background,
            0.45,
        );
        if let Some(c) = qt_theme_color(std::ptr::null(), 12 /* Highlight */) {
            theme.palette.selection = c;
            theme.palette.accent = c;
        }
        if let Some(c) = qt_theme_color(std::ptr::null(), 14 /* Link */) {
            theme.palette.link = c;
        }
        if let Some(font) = qt_theme_font(false) {
            theme.ui_font = font;
        }
        if let Some(font) = qt_theme_font(true) {
            theme.monospace_font = font;
        }
        theme.dark = dark;
        theme
    }
}

unsafe fn set_qt_pen(painter: *mut QPainter, color: &QColor, width: i32) {
    let mut pen = MaybeUninit::<QPen>::uninit();
    QPen_initColor(pen.as_mut_ptr(), color);
    let mut pen = pen.assume_init();
    QPen_setWidth(&mut pen, width.max(1));
    QPainter_setPen(painter, &pen);
    QPen_destroy(&mut pen);
}

unsafe fn set_qt_no_pen(painter: *mut QPainter) {
    let mut pen = MaybeUninit::<QPen>::uninit();
    QPen_initStyle(pen.as_mut_ptr(), 0 /* Qt::NoPen */);
    let mut pen = pen.assume_init();
    QPainter_setPen(painter, &pen);
    QPen_destroy(&mut pen);
}

unsafe fn set_qt_brush(painter: *mut QPainter, color: &QColor) {
    let mut brush = MaybeUninit::<QBrush>::uninit();
    QBrush_initColor(brush.as_mut_ptr(), color, 1 /* Qt::SolidPattern */);
    let mut brush = brush.assume_init();
    QPainter_setBrush(painter, &brush);
    QBrush_destroy(&mut brush);
}

unsafe fn set_qt_no_brush(painter: *mut QPainter) {
    let mut brush = MaybeUninit::<QBrush>::uninit();
    QBrush_initDefault(brush.as_mut_ptr());
    let mut brush = brush.assume_init();
    QPainter_setBrush(painter, &brush);
    QBrush_destroy(&mut brush);
}

unsafe fn draw_canvas(
    painter: *mut QPainter,
    w: i32,
    h: i32,
    commands: &[crate::canvas::DrawCommand],
    theme: &crate::theme::Theme,
) {
    use crate::canvas::DrawCommand;
    use std::mem::MaybeUninit;

    let full = QRect {
        x1: 0,
        y1: 0,
        x2: w - 1,
        y2: h - 1,
    };
    let backdrop = color_to_qcolor(theme.palette.background);
    QPainter_fillRect(painter, &full, &backdrop);

    let mut stroke = color_to_qcolor(theme.palette.foreground);
    let mut fill = color_to_qcolor(theme.palette.background);
    let mut stroke_width = 1i32;
    let mut current_font: Option<crate::canvas::FontSpec> = None;
    let mut clip_depth = 0usize;

    for cmd in commands {
        match cmd {
            DrawCommand::Clear(c) => {
                let qc = color_to_qcolor(*c);
                QPainter_save(painter);
                QPainter_setClipping(painter, false);
                QPainter_fillRect(painter, &full, &qc);
                QPainter_restore(painter);
            }
            DrawCommand::SetColor(c) => {
                stroke = color_to_qcolor(*c);
            }
            DrawCommand::SetFill(c) => {
                fill = color_to_qcolor(*c);
            }
            DrawCommand::SetStrokeWidth(width) => {
                stroke_width = (*width).max(1);
            }
            DrawCommand::Line { x1, y1, x2, y2 } => {
                set_qt_pen(painter, &stroke, stroke_width);
                let line = QLine {
                    x1: *x1 as c_int,
                    y1: *y1 as c_int,
                    x2: *x2 as c_int,
                    y2: *y2 as c_int,
                };
                QPainter_drawLines(painter, &line, 1);
            }
            DrawCommand::Rect {
                x,
                y,
                w: rw,
                h: rh,
                fill: do_fill,
            } => {
                let r = QRect {
                    x1: *x as c_int,
                    y1: *y as c_int,
                    x2: x.saturating_add(*rw).saturating_sub(1) as c_int,
                    y2: y.saturating_add(*rh).saturating_sub(1) as c_int,
                };
                if *do_fill {
                    QPainter_fillRect(painter, &r, &fill);
                } else {
                    set_qt_pen(painter, &stroke, stroke_width);
                    set_qt_no_brush(painter);
                    QPainter_drawRects(painter, &r, 1);
                }
            }
            DrawCommand::Ellipse {
                x,
                y,
                w: ew,
                h: eh,
                fill: do_fill,
            } => {
                let r = QRect {
                    x1: *x as c_int,
                    y1: *y as c_int,
                    x2: x.saturating_add(*ew).saturating_sub(1) as c_int,
                    y2: y.saturating_add(*eh).saturating_sub(1) as c_int,
                };
                if *do_fill {
                    set_qt_no_pen(painter);
                    set_qt_brush(painter, &fill);
                } else {
                    set_qt_pen(painter, &stroke, stroke_width);
                    set_qt_no_brush(painter);
                }
                QPainter_drawEllipse(painter, &r);
            }
            DrawCommand::RoundRect {
                x,
                y,
                w: rw,
                h: rh,
                radius,
                fill: do_fill,
            } => {
                let r = QRectF {
                    x: *x as f64,
                    y: *y as f64,
                    w: *rw as f64,
                    h: *rh as f64,
                };
                if *do_fill {
                    set_qt_no_pen(painter);
                    set_qt_brush(painter, &fill);
                } else {
                    set_qt_pen(painter, &stroke, stroke_width);
                    set_qt_no_brush(painter);
                }
                let radius = (*radius).max(0) as f64;
                QPainter_drawRoundedRect(painter, &r, radius, radius, 0 /* AbsoluteSize */);
            }
            DrawCommand::PushClip { x, y, w: cw, h: ch } => {
                QPainter_save(painter);
                let clip = if *cw <= 0 || *ch <= 0 {
                    QRect {
                        x1: 0,
                        y1: 0,
                        x2: -1,
                        y2: -1,
                    }
                } else {
                    QRect {
                        x1: *x as c_int,
                        y1: *y as c_int,
                        x2: x.saturating_add(*cw).saturating_sub(1) as c_int,
                        y2: y.saturating_add(*ch).saturating_sub(1) as c_int,
                    }
                };
                QPainter_setClipRect(painter, &clip, 2 /* Qt::IntersectClip */);
                clip_depth += 1;
            }
            DrawCommand::PopClip => {
                if clip_depth > 0 {
                    QPainter_restore(painter);
                    clip_depth -= 1;
                }
            }
            DrawCommand::Image { image, x, y, w: iw, h: ih } => {
                if image.is_empty() || *iw <= 0 || *ih <= 0 {
                    continue;
                }
                let mut qimage = MaybeUninit::<QImage>::uninit();
                QImage_init(
                    qimage.as_mut_ptr(),
                    image.rgba().as_ptr(),
                    image.width() as c_int,
                    image.height() as c_int,
                    (image.width() * 4) as c_int,
                    QT_IMAGE_FORMAT_RGBA8888,
                    std::ptr::null(),
                    std::ptr::null(),
                );
                let mut qimage = qimage.assume_init();
                QPainter_setRenderHint(painter, 0x04 /* Qt::SmoothPixmapTransform */, true);
                let target = QRectF {
                    x: *x as f64,
                    y: *y as f64,
                    w: *iw as f64,
                    h: *ih as f64,
                };
                let source = QRectF {
                    x: 0.0,
                    y: 0.0,
                    w: image.width() as f64,
                    h: image.height() as f64,
                };
                QPainter_drawImage(painter, &target, &qimage, &source, 0);
                QImage_destroy(&mut qimage);
            }
            DrawCommand::SetFont(font) => {
                current_font = Some(font.clone());
            }
            DrawCommand::Text { x, y, text } => {
                if let Some(font) = &current_font {
                    let mut qfont = canvas_qfont(font);
                    QPainter_setFont(painter, &qfont);
                    QFont_destroy(&mut qfont);
                }
                set_qt_pen(painter, &stroke, 1);
                let qs = QString::from_str(text);
                let pos = QPointF {
                    x: *x as f64,
                    y: *y as f64,
                };
                QPainter_drawText(painter, &pos, &qs);
            }
        }
    }
    while clip_depth > 0 {
        QPainter_restore(painter);
        clip_depth -= 1;
    }
}

/// Recolor a widget through its QPalette, never a stylesheet: QSS would take the
/// widget off the native style and cost it its own border and padding.
///
/// Each color is applied to a palette built fresh from the default-constructed
/// one, which is the application's. That is what lets either color go back to
/// `Inherit` on its own: an inherited color is a role left alone, so it comes out
/// of the theme's palette, while the other one is set over the top of it.
///
/// Both role lists cover all three families a styled widget draws from — an entry
/// widget reads Text/Base, a label WindowText/Window, a combo's closed state and a
/// spin box's steppers ButtonText/Button — so no widget kind needs its own case.
unsafe fn apply_widget_colors(w: *mut c_void, fg: crate::types::Color, bg: crate::types::Color) {
    use std::mem::MaybeUninit;
    let mut pal = MaybeUninit::<QPalette>::uninit();
    QPalette_initDefault(pal.as_mut_ptr());
    set_palette_role(pal.as_mut_ptr(), fg, &[6, 0, 8, 14]); // Text, WindowText, ButtonText, Link
    set_palette_role(pal.as_mut_ptr(), bg, &[9, 10, 1]); // Base, Window, Button
    QWidget_setPalette(w, pal.as_ptr());
    QPalette_destroy(pal.as_mut_ptr());
}

/// Paint one color over the given roles of `pal`, for every color group (5 is
/// QPalette::All). `Inherit` sets nothing, leaving the theme's own brush there.
unsafe fn set_palette_role(pal: *mut QPalette, c: crate::types::Color, roles: &[c_int]) {
    if c == crate::types::Color::Inherit {
        return;
    }
    let qcolor = color_to_qcolor(c);
    let mut brush = MaybeUninit::<QBrush>::uninit();
    QBrush_initColor(brush.as_mut_ptr(), &qcolor, 1 /* Qt::SolidPattern */);
    for &role in roles {
        QPalette_setBrush(pal, 5, role, brush.as_ptr());
    }
    // QBrush and QPalette hold a refcounted d-ptr; QColor does not.
    QBrush_destroy(brush.as_mut_ptr());
}

fn color_to_qcolor(c: crate::types::Color) -> QColor {
    use crate::types::Color;
    use std::mem::MaybeUninit;
    let rgba = match c {
        // A canvas paints onto a bare paint device, which has no palette role to
        // inherit from, so the only thing `Inherit` can mean here is the default.
        Color::Inherit | Color::Black => 0xFF000000u32,
        Color::White => 0xFFFFFFFF,
        Color::Red => 0xFFFF0000,
        Color::Green => 0xFF00FF00,
        Color::Blue => 0xFF0000FF,
        Color::Custom(r, g, b) => 0xFF000000 | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32),
    };
    let mut qc = MaybeUninit::<QColor>::uninit();
    unsafe {
        QColor_initRgba(qc.as_mut_ptr(), rgba);
    }
    unsafe { qc.assume_init() }
}

/// Show `range` as the field's selection, against `text` — the text the field is
/// holding, which is what a range has to be measured and clamped against.
///
/// `SelRange` counts characters and Qt counts the UTF-16 units they occupy, so the
/// two ends are converted rather than cast. A range reaching past the end of the
/// text selects up to the end, and an empty or backwards one selects nothing, on the
/// same reasoning as a table dropping rows it no longer has: a selection can be
/// declared before the text it names arrives, or outlive it.
unsafe fn apply_sel_range(edit: *mut QLineEdit, range: SelRange, text: &str) {
    match range {
        SelRange::None => QLineEdit_deselect(edit),
        SelRange::All => QLineEdit_selectAll(edit),
        SelRange::Range(start, end) if end > start => {
            let units = |chars: usize| -> c_int {
                text.chars().take(chars).map(char::len_utf16).sum::<usize>() as c_int
            };
            let (start, end) = (units(start), units(end));
            QLineEdit_setSelection(edit, start, end - start);
        }
        SelRange::Range(..) => QLineEdit_deselect(edit),
    }
}

/// Paint `rows` as the table's whole selection, a row at a time across every column
/// — the view selects by row, so a range that stopped short of the last column would
/// leave the rest of the row unpainted.
///
/// A row past the end is dropped rather than handed to Qt: `rows` comes from a model
/// that may have been written before the table was filled, or by a program counting
/// rows that are no longer there.
///
/// The caller holds `suppress_echo`. Every change here makes Qt report a new
/// selection, and none of them came from the user.
unsafe fn paint_selection(table: *mut QTableWidget, rows: &[usize]) {
    QAbstractItemView_clearSelection(table as *mut c_void);
    let row_count = QTableWidget_rowCount(table) as usize;
    let last_col = QTableWidget_columnCount(table) - 1;
    if last_col < 0 {
        return;
    }
    for &row in rows.iter().filter(|&&r| r < row_count) {
        let range = QTableWidgetSelectionRange {
            top: row as c_int,
            left: 0,
            bottom: row as c_int,
            right: last_col,
        };
        QTableWidget_setRangeSelected(table, &range, true);
    }
}

/// Re-divide the table's width among its columns.
///
/// The width divided is the viewport's, not the table's: the viewport is what is left
/// once the frame and the vertical scrollbar have taken theirs, and it is the only
/// number the columns can add up to without one of them being cut off. The table's
/// own width overstates it by a scrollbar exactly when the rows overflow.
///
/// Two modes. With no fixed widths the declared weights divide all of the width, as
/// before. As soon as one column pins a width, the columns are sized exactly; if
/// they still fit, the last one takes the leftover, and if they do not, their widths
/// are left alone and the horizontal scrollbar is allowed — qBittorrent's transfer
/// list behaves this way at its minimum window size.
///
/// Called from everything that can move either side of that division, so it has to be
/// safe at any time and in any order: it does nothing until there are columns, specs
/// for them, and a viewport with a real width — before the window is on screen there
/// is none, and the resize that gives it one calls back here.
unsafe fn apply_column_widths(table: *mut QTableWidget, specs: &[ColumnSpec]) {
    let count = QTableWidget_columnCount(table) as usize;
    if count == 0 || specs.len() != count {
        return;
    }
    let viewport = QAbstractScrollArea_viewport(table as *const c_void);
    if viewport.is_null() {
        return;
    }
    let rect = QWidget_contentsRect(viewport);
    let usable = rect.x2 - rect.x1 + 1;
    if usable <= 0 {
        return;
    }

    let has_fixed = specs.iter().any(|spec| spec.width > 0);
    if !has_fixed {
        QAbstractScrollArea_setHorizontalScrollBarPolicy(table as *mut c_void, 1);
        let weights: Vec<i32> = specs.iter().map(|spec| spec.weight).collect();
        for (c, w) in crate::layout::column_widths(&weights, usable)
            .into_iter()
            .enumerate()
        {
            QTableView_setColumnWidth(table, c as c_int, w);
        }
        return;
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
        // Columns without a width share whatever the fixed ones left over.
        let remaining = (usable - fixed_total).max(0);
        if remaining > 0 {
            let weights: Vec<i32> = flexible.iter().map(|&i| specs[i].weight).collect();
            for (slot, w) in crate::layout::column_widths(&weights, remaining)
                .into_iter()
                .enumerate()
            {
                widths[flexible[slot]] = w;
            }
        } else {
            for &i in &flexible {
                widths[i] = 100;
            }
        }
    }

    let total: i32 = widths.iter().sum();
    if total <= usable {
        // The last column takes the remainder, exactly like qBittorrent's
        // stretch-last-section-off table with a wider window.
        if let Some(last) = widths.len().checked_sub(1) {
            widths[last] += usable - total;
        }
        QAbstractScrollArea_setHorizontalScrollBarPolicy(table as *mut c_void, 1);
    } else {
        QAbstractScrollArea_setHorizontalScrollBarPolicy(table as *mut c_void, 0);
    }
    for (c, w) in widths.into_iter().enumerate() {
        QTableView_setColumnWidth(table, c as c_int, w.max(1));
    }
}

const ALIGN_LEFT: c_int = 0x0001;
const ALIGN_RIGHT: c_int = 0x0002;
const ALIGN_HCENTER: c_int = 0x0004;
const ALIGN_VCENTER: c_int = 0x0080;

const ROLE_DISPLAY: c_int = 0;
const ROLE_DECORATION: c_int = 1;
const ROLE_FONT: c_int = 6;
const ROLE_TEXT_ALIGNMENT: c_int = 7;
const ROLE_BACKGROUND: c_int = 8;
const ROLE_FOREGROUND: c_int = 9;

const QMETATYPE_FONT: c_int = 64;
const QMETATYPE_BRUSH: c_int = 66;
const QMETATYPE_ICON: c_int = 69;
const QFONT_WEIGHT_BOLD: c_int = 75;

/// A cell string's optional decoration prefix:
/// `\u{1}icon=…;fg=#rrggbb;bg=#rrggbb;bold=1;align=right;progress=123\u{2}text`.
#[derive(Default)]
struct CellMarkup {
    icon: Option<String>,
    fg: Option<crate::types::Color>,
    bg: Option<crate::types::Color>,
    bold: bool,
    align: Option<c_int>,
    /// Tenths of a percent, as the progress bar's 0..1000 range.
    progress: Option<i32>,
    /// Draw the progress bar disabled/grey (paused or errored torrents).
    disabled: bool,
    /// Explicit height for this row (filter-sidebar section gaps).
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

/// `#rrggbb`, or `#aarrggbb` (the alpha is ignored: item brushes are opaque).
fn parse_hex_color(value: &str) -> Option<crate::types::Color> {
    let hex = value.strip_prefix('#')?;
    let hex = if hex.len() == 8 { &hex[2..] } else { hex };
    if hex.len() != 6 {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    Some(crate::types::Color::Custom(byte(0)?, byte(2)?, byte(4)?))
}

fn parse_alignment(value: Option<&str>) -> c_int {
    match value.map(str::trim) {
        Some("right") => ALIGN_RIGHT | ALIGN_VCENTER,
        Some("center") => ALIGN_HCENTER | ALIGN_VCENTER,
        _ => ALIGN_LEFT | ALIGN_VCENTER,
    }
}

unsafe fn clear_item_data(item: *mut QTableWidgetItem, role: c_int) {
    // QVariant(int typeId, const void* copy) is the exported constructor; type
    // id 0 (UnknownType) makes an invalid variant, which clears the role.
    let mut variant = MaybeUninit::<QVariant>::uninit();
    QVariant_initTyped(variant.as_mut_ptr(), 0, std::ptr::null());
    QTableWidgetItem_setData(item, role, variant.as_ptr());
    QVariant_destroy(variant.as_mut_ptr());
}

unsafe fn apply_item_alignment(item: *mut QTableWidgetItem, align: c_int) {
    let mut variant = MaybeUninit::<QVariant>::uninit();
    QVariant_initInt(variant.as_mut_ptr(), align);
    QTableWidgetItem_setData(item, ROLE_TEXT_ALIGNMENT, variant.as_ptr());
    QVariant_destroy(variant.as_mut_ptr());
}

unsafe fn set_item_text(item: *mut QTableWidgetItem, text: &str) {
    let qs = QString::from_str(text);
    let mut variant = MaybeUninit::<QVariant>::uninit();
    QVariant_initString(variant.as_mut_ptr(), &qs);
    QTableWidgetItem_setData(item, ROLE_DISPLAY, variant.as_ptr());
    QVariant_destroy(variant.as_mut_ptr());
}

unsafe fn set_item_icon(item: *mut QTableWidgetItem, icon: &QIcon) {
    let mut variant = MaybeUninit::<QVariant>::uninit();
    QVariant_initTyped(
        variant.as_mut_ptr(),
        QMETATYPE_ICON,
        icon as *const QIcon as *const c_void,
    );
    QTableWidgetItem_setData(item, ROLE_DECORATION, variant.as_ptr());
    QVariant_destroy(variant.as_mut_ptr());
}

unsafe fn set_item_brush(item: *mut QTableWidgetItem, role: c_int, color: crate::types::Color) {
    let qcolor = color_to_qcolor(color);
    let mut brush = MaybeUninit::<QBrush>::uninit();
    QBrush_initColor(brush.as_mut_ptr(), &qcolor, 1);
    let mut variant = MaybeUninit::<QVariant>::uninit();
    QVariant_initTyped(
        variant.as_mut_ptr(),
        QMETATYPE_BRUSH,
        brush.as_ptr() as *const c_void,
    );
    QTableWidgetItem_setData(item, role, variant.as_ptr());
    QVariant_destroy(variant.as_mut_ptr());
    QBrush_destroy(brush.as_mut_ptr());
}

unsafe fn set_item_bold(item: *mut QTableWidgetItem) {
    let mut font = MaybeUninit::<QFont>::uninit();
    QApplication_font(font.as_mut_ptr());
    let mut font = font.assume_init();
    QFont_setWeight(&mut font, QFONT_WEIGHT_BOLD);
    let mut variant = MaybeUninit::<QVariant>::uninit();
    QVariant_initTyped(
        variant.as_mut_ptr(),
        QMETATYPE_FONT,
        &font as *const QFont as *const c_void,
    );
    QTableWidgetItem_setData(item, ROLE_FONT, variant.as_ptr());
    QVariant_destroy(variant.as_mut_ptr());
    QFont_destroy(&mut font);
}

unsafe fn apply_progress_value(bar: *mut QProgressBar, value: i32) {
    QProgressBar_setValue(bar, value);
    let text = format!("{:.1}%", value as f64 / 10.0);
    let qs = QString::from_str(&text);
    QProgressBar_setFormat(bar, &qs);
}

unsafe fn apply_range(widget: *mut c_void, kind: WidgetKind, lo: c_int, hi: c_int) {
    match kind {
        WidgetKind::Slider => QAbstractSlider_setRange(widget as *mut QSlider, lo, hi),
        WidgetKind::SpinBox => QSpinBox_setRange(widget as *mut QSpinBox, lo, hi),
        WidgetKind::ProgressBar => QProgressBar_setRange(widget as *mut QProgressBar, lo, hi),
        _ => {}
    }
}

impl Default for Qt5Backend {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Qt5Backend {
    fn drop(&mut self) {
        // Workers may still hold a Waker. Clearing the window under the same
        // lock the waker takes means no post can race the destruction below.
        *self
            .wake_state
            .window
            .lock()
            .expect("qt wake mutex poisoned") = None;
        unsafe {
            // Before the windows go, not after: `~QObject` takes the filter out of
            // the lists of everything it watches, and those lists are the windows'.
            if let Some(filter) = self.resize_filter.take() {
                filter.destroy();
            }
            if let Some(filter) = self.shortcut_filter.take() {
                filter.destroy();
            }
            widgets::clear_self_drawn();
            self.widgets.clear();
            self.central = std::ptr::null_mut();
            if !self.main_window.is_null() {
                QMainWindow_destroy(self.main_window as *mut QMainWindow);
                std::alloc::dealloc(self.main_window as *mut u8, self.main_window_layout);
                self.main_window = std::ptr::null_mut();
            }
            if !self.app.is_null() {
                QApplication_destroy(self.app as *mut QApplication);
                std::alloc::dealloc(self.app as *mut u8, self.app_layout);
                self.app = std::ptr::null_mut();
            }
            // Last, once nothing is left to measure: the other half of the pair at
            // `init_qt`, whose `QFont` is already given back. A value type owned by
            // nobody else — no parent deletes it, which is why it was never freed.
            if !self.font_metrics.is_null() {
                QFontMetrics_destroy(self.font_metrics);
                std::alloc::dealloc(self.font_metrics as *mut u8, layout_for::<QFontMetrics>());
                self.font_metrics = std::ptr::null_mut();
            }
        }
    }
}

pub(super) fn parse_shortcut_spec(text: &str) -> Option<String> {
    let (key, mods) = crate::shortcut::parse_spec(text)?;
    Some(crate::shortcut::sequence_string(key, mods))
}

impl Services for Qt5Backend {
    fn push_updates(&mut self, updates: Vec<InboundUpdate>) {
        for u in updates {
            match u {
                InboundUpdate::Create { id, parent, kind } => {
                    if self.root_id.is_none() {
                        self.root_id = Some(id);
                    }
                    unsafe { self.create_widget(id, parent, kind) };
                }
                InboundUpdate::Destroy { id } => {
                    // A closing dialog pops off the window stack, so subsequent
                    // widgets are parented to the window underneath it again.
                    if self.kinds.get(&id) == Some(&WidgetKind::Window) {
                        let widget = self
                            .widgets
                            .get(&id)
                            .copied()
                            .unwrap_or(std::ptr::null_mut());
                        self.window_stack
                            .retain(|e| e.widget as *mut c_void != widget);
                    }
                    if self.kinds.get(&id) == Some(&WidgetKind::Table) {
                        self.table_cells.retain(|_, (owner, _, _)| *owner != id);
                    }
                    self.table_cells.remove(&id);
                    // Tracked IME composition and shortcut bindings must see the
                    // native widget pointer before it leaves the map.
                    widget_shortcuts::forget(self, id);
                    if let Some(widget) = self.widgets.remove(&id) {
                        widgets::forget_self_drawn(widget);
                        if !widget.is_null() {
                            unsafe {
                                // deleteLater is deferred; hide now so a node that
                                // sat in a table cell cannot paint at its old
                                // position for another event-loop turn.
                                QWidget_hide(widget as *mut QWidget);
                                QObject_deleteLater(widget as *mut QWidget);
                            }
                        }
                    }
                    self.kinds.remove(&id);
                    self.texts.remove(&id);
                    self.hrefs.remove(&id);
                    self.combo_options.remove(&id);
                    self.ranges.remove(&id);
                    self.tab_selected.remove(&id);
                    self.colors.remove(&id);
                    self.selections.remove(&id);
                    self.sel_ranges.remove(&id);
                    self.column_specs.remove(&id);
                    self.table_refits.remove(&id);
                    self.table_row_heights.remove(&id);
                    self.row_height_overrides
                        .retain(|(owner, _), _| *owner != id);
                    self.progress_cells.retain(|(owner, _, _), _| *owner != id);
                    self.leading_icons.remove(&id);
                    self.table_viewports.retain(|&(_, e)| e != id);
                    self.canvases.remove(&id);
                }
                InboundUpdate::SetProp {
                    id,
                    prop: (kind, value),
                } => {
                    unsafe { self.apply_prop(id, kind, value) };
                }
                InboundUpdate::SetCell {
                    table,
                    child,
                    row,
                    column,
                } => {
                    self.table_cells.insert(child, (table, row, column));
                    self.attach_cell_widget(table, child, row, column);
                }
                InboundUpdate::SetShortcuts { id, shortcuts } => {
                    widget_shortcuts::sync(self, id, shortcuts);
                }
            }
        }
    }

    fn pull_updates(&mut self) -> Vec<OutboundUpdate> {
        std::mem::take(&mut self.pending_outbound)
    }

    fn process_events(&mut self) {
        unsafe {
            if !self.app.is_null() {
                QCoreApplication_processEvents(0x04); // WaitForMoreEvents — blocks until event arrives
            }
            if self.wake_state.pending.swap(false, Ordering::SeqCst) {
                if let Some(rid) = self.root_id {
                    self.fire_event(rid, Event::Tick);
                }
            }
        }
    }

    fn exec_modal(&mut self, id: EltId) -> bool {
        let Some(&widget) = self.widgets.get(&id) else {
            return false;
        };
        // exec() shows it, so from here on its real size is the one to lay out
        // in — a re-layout during the modal loop must not fall back to the
        // declared size.
        if let Some(entry) = self.window_stack.last_mut() {
            entry.on_screen = true;
        }
        // Qt remembers a widget focused before it is shown and gives it focus
        // when exec() maps the dialog.
        self.apply_pending_focus();
        // exec() shows the dialog — with its children already created, they come
        // up with it — and runs a nested event loop until `end_modal`, Esc, or
        // the window manager's close button ends it.
        unsafe { QDialog_exec(widget as *mut QDialog) != 0 }
    }

    fn end_modal(&mut self, accept: bool) {
        // The innermost window is the dialog currently in exec_modal; the main
        // window sits at the bottom of the stack and is never "done".
        if self.window_stack.len() < 2 {
            return;
        }
        if let Some(entry) = self.window_stack.last() {
            unsafe { QDialog_done(entry.widget as *mut QDialog, accept as c_int) };
        }
    }

    fn msgbox(&mut self, kind: MsgBoxKind, title: &str, msg: &str) {
        unsafe {
            let qt_title = QString::from_str(title);
            let qt_text = QString::from_str(msg);
            let parent = self.main_window as *mut QWidget;
            match kind {
                MsgBoxKind::Info => {
                    QMessageBox_information(parent, &qt_title, &qt_text, OK_BUTTON, NO_DEFAULT);
                }
                MsgBoxKind::Warning => {
                    QMessageBox_warning(parent, &qt_title, &qt_text, OK_BUTTON, NO_DEFAULT);
                }
                MsgBoxKind::Error => {
                    QMessageBox_critical(parent, &qt_title, &qt_text, OK_BUTTON, NO_DEFAULT);
                }
            }
        }
    }

    fn confirm(&mut self, title: &str, msg: &str) -> bool {
        unsafe {
            let qt_title = QString::from_str(title);
            let qt_text = QString::from_str(msg);
            let parent = self.main_window as *mut QWidget;
            let result = QMessageBox_question(
                parent,
                &qt_title,
                &qt_text,
                YES_BUTTON | NO_BUTTON,
                NO_BUTTON,
            );
            result == YES_BUTTON
        }
    }

    fn open_file_dialog(&mut self, title: &str, filter: &str) -> Option<PathBuf> {
        unsafe {
            let caption = QString::from_str(title);
            let dir = QString::from_str("");
            let filt = QString::from_str(filter);
            read_file_string(|ret| {
                QFileDialog_getOpenFileName(
                    ret,
                    self.main_window as *mut QWidget,
                    &caption,
                    &dir,
                    &filt,
                    std::ptr::null_mut(),
                    0,
                )
            })
        }
    }

    fn save_file_dialog(&mut self, title: &str, filter: &str) -> Option<PathBuf> {
        unsafe {
            let caption = QString::from_str(title);
            let dir = QString::from_str("");
            let filt = QString::from_str(filter);
            read_file_string(|ret| {
                QFileDialog_getSaveFileName(
                    ret,
                    self.main_window as *mut QWidget,
                    &caption,
                    &dir,
                    &filt,
                    std::ptr::null_mut(),
                    0,
                )
            })
        }
    }

    fn pick_directory_dialog(&mut self, title: &str) -> Option<PathBuf> {
        unsafe {
            let caption = QString::from_str(title);
            let dir = QString::from_str("");
            read_file_string(|ret| {
                QFileDialog_getExistingDirectory(
                    ret,
                    self.main_window as *mut QWidget,
                    &caption,
                    &dir,
                    0,
                )
            })
        }
    }

    fn set_clipboard_text(&mut self, text: &str) {
        unsafe {
            let clip = QGuiApplication_clipboard();
            if clip.is_null() {
                return;
            }
            let qs = QString::from_str(text);
            QClipboard_setText(clip, &qs, 0);
        }
    }

    fn get_clipboard_text(&mut self) -> Option<String> {
        unsafe {
            let clip = QGuiApplication_clipboard();
            if clip.is_null() {
                return None;
            }
            let mut ret = MaybeUninit::<QString>::uninit();
            QClipboard_text(ret.as_mut_ptr(), clip, 0);
            let text = ret.assume_init().to_string_lossy();
            (!text.is_empty()).then_some(text)
        }
    }

    fn show_context_menu(&mut self, items: &[MenuItem]) -> Option<usize> {
        // Parent to the active top window: the main window normally, or the
        // innermost modal dialog while one is on the stack (same rule as
        // shortcut installation and native dialogs).
        let parent = match self.window_stack.last() {
            Some(entry) if entry.widget as *mut c_void != self.central => entry.widget,
            _ => self.main_window as *mut QWidget,
        };
        unsafe {
            let menu_layout = layout_for::<QMenu>();
            let menu = std::alloc::alloc_zeroed(menu_layout) as *mut QMenu;
            QMenu_init(menu, parent);

            let mut action_ptrs: Vec<*mut QAction> = Vec::with_capacity(items.len());
            for item in items {
                if item.separator {
                    let p = QMenu_addSeparator(menu);
                    action_ptrs.push(p);
                } else {
                    let qs = QString::from_str(&item.label);
                    let p = QMenu_addAction(menu, &qs);
                    action_ptrs.push(p);
                }
            }

            let pt = QCursor_pos();
            let chosen = QMenu_exec(menu, &pt, std::ptr::null_mut());
            let result = if !chosen.is_null() {
                action_ptrs.iter().position(|&p| p == chosen)
            } else {
                None
            };

            QMenu_destroy(menu);
            std::alloc::dealloc(menu as *mut u8, menu_layout);
            result
        }
    }

    fn color_dialog(&mut self, initial: crate::types::Color) -> Option<crate::types::Color> {
        native_dialogs::color(self, initial)
    }

    fn font_dialog(&mut self, initial: crate::types::Font) -> Option<crate::types::Font> {
        native_dialogs::font(self, initial)
    }

    fn input_text(
        &mut self,
        title: &str,
        label: &str,
        initial: &str,
        password: bool,
    ) -> Option<String> {
        native_dialogs::input_text(self, title, label, initial, password)
    }

    fn input_int(
        &mut self,
        title: &str,
        label: &str,
        initial: i64,
        min: i64,
        max: i64,
        step: i64,
    ) -> Option<i64> {
        native_dialogs::input_int(self, title, label, initial, min, max, step)
    }

    fn input_double(
        &mut self,
        title: &str,
        label: &str,
        initial: f64,
        min: f64,
        max: f64,
        decimals: i32,
    ) -> Option<f64> {
        native_dialogs::input_double(self, title, label, initial, min, max, decimals)
    }

    fn input_item(
        &mut self,
        title: &str,
        label: &str,
        items: &[String],
        current: usize,
        editable: bool,
    ) -> Option<usize> {
        native_dialogs::input_item(self, title, label, items, current, editable)
    }

    fn progress_dialog_open(
        &mut self,
        title: &str,
        label: &str,
        min: i64,
        max: i64,
        cancelable: bool,
    ) -> u64 {
        native_dialogs::progress_open(self, title, label, min, max, cancelable)
    }

    fn progress_dialog_set_value(&mut self, id: u64, value: i64, label: &str) {
        native_dialogs::progress_set_value(self, id, value, label)
    }

    fn progress_dialog_cancelled(&self, id: u64) -> bool {
        native_dialogs::progress_cancelled(self, id)
    }

    fn progress_dialog_close(&mut self, id: u64) -> bool {
        native_dialogs::progress_close(self, id)
    }

    fn window_handle(&self) -> WindowHandle {
        WindowHandle(self.main_window as usize)
    }

    fn content_size(&self) -> Option<(i32, i32)> {
        let entry = self.window_stack.last()?;
        if !entry.on_screen || entry.widget.is_null() {
            return None;
        }
        let r = unsafe { QWidget_contentsRect(entry.widget) };
        let (w, h) = (r.x2 - r.x1 + 1, r.y2 - r.y1 + 1);
        (w > 0 && h > 0).then_some((w, h))
    }

    fn wake(&self) {
        if self.wake_state.pending.swap(true, Ordering::SeqCst) {
            return;
        }
        let window = self
            .wake_state
            .window
            .lock()
            .expect("qt wake mutex poisoned");
        if let Some(window) = *window {
            unsafe { post_user_event(window as *mut c_void) };
        }
    }

    fn waker(&self) -> crate::mpsc::Waker {
        let state = Arc::clone(&self.wake_state);
        crate::mpsc::Waker::new(move || {
            // Coalesce a burst of sends into one native wake event: the single
            // Tick that follows drains the whole channel.
            if state.pending.swap(true, Ordering::SeqCst) {
                return;
            }
            let window = state.window.lock().expect("qt wake mutex poisoned");
            if let Some(window) = *window {
                unsafe { post_user_event(window as *mut c_void) };
            }
        })
    }

    fn theme(&self) -> crate::theme::Theme {
        current_platform_theme()
    }

    fn theme_refresher(&self) -> Option<fn() -> crate::theme::Theme> {
        Some(current_platform_theme)
    }

    fn style_name(&self) -> String {
        unsafe {
            let style = QApplication_style();
            if style.is_null() {
                return "unknown".to_string();
            }
            let mut name = MaybeUninit::<QString>::uninit();
            QObject_objectName(name.as_mut_ptr(), style);
            name.assume_init().to_string_lossy()
        }
    }

    fn natural_button_size(
        &self,
        text: Option<&str>,
        icon: Option<&str>,
        icon_size: i32,
        flat: bool,
    ) -> (i32, i32) {
        unsafe {
            let button = self.alloc_child::<QPushButton>();
            let label = QString::from_str(text.unwrap_or(""));
            QPushButton_init(button, &label, std::ptr::null_mut());
            if let Some(name) = icon {
                let mut qicon = self.make_icon(name);
                QAbstractButton_setIcon(button, &qicon);
                QIcon_destroy(&mut qicon);
            }
            if icon_size > 0 {
                let size = QSize {
                    w: icon_size,
                    h: icon_size,
                };
                QAbstractButton_setIconSize(button as *mut c_void, &size);
            }
            if flat {
                QPushButton_setFlat(button, true);
            }
            let hint = QPushButton_sizeHint(button as *const c_void);
            let min = QPushButton_minimumSizeHint(button as *const c_void);
            let size = (hint.w.max(min.w), hint.h.max(min.h));
            QPushButton_destroy(button);
            cpp_operator_delete(button as *mut u8);
            size
        }
    }

    fn text_metrics_resolver(&self) -> Option<crate::canvas::TextMetricsResolver> {
        Some((qt_measure_text, qt_font_metrics))
    }

    fn measure_text(&self, font: &crate::canvas::FontSpec, text: &str) -> (i32, i32) {
        qt_measure_text(font, text)
    }

    fn font_metrics(&self, font: &crate::canvas::FontSpec) -> crate::canvas::FontMetrics {
        qt_font_metrics(font)
    }

    fn query(&self, id: EltId, what: crate::types::QueryKind) -> (i32, i32) {
        let kind = self.kinds.get(&id).copied();
        // Self-drawn widgets are measured by the core layout from
        // `SelfDrawn::size()`, not from their last allocated canvas.
        let text = self.get_text_for_widget(id);

        // Ask the widget itself first — Qt's hint accounts for the style's
        // button margins, frame widths and font, which a font-metric estimate
        // cannot. The estimates below remain the fallback for a node whose
        // native widget does not exist yet, or one Qt has no hint for.
        if let (Some(kind), Some(&widget)) = (kind, self.widgets.get(&id)) {
            if !widget.is_null() {
                if let Some(size) = unsafe { native_hint(widget, kind, what) } {
                    return size;
                }
            }
        }

        unsafe {
            if self.font_metrics.is_null() {
                return self.fallback_query(kind, &text, what);
            }
            let fm = self.fm();
            match what {
                crate::types::QueryKind::SizeHint => match kind {
                    Some(WidgetKind::Button) => {
                        let qs = QString::from_str(&text);
                        let w = QFontMetrics_horizontalAdvance(fm, &qs, -1) + 20;
                        let h = QFontMetrics_lineSpacing(fm) + 8;
                        (w, h)
                    }
                    Some(
                        WidgetKind::TextField
                        | WidgetKind::SpinBox
                        | WidgetKind::DoubleSpinBox
                        | WidgetKind::DatePicker
                        | WidgetKind::TimePicker,
                    ) => (150, QFontMetrics_lineSpacing(fm) + 12),
                    Some(WidgetKind::Table | WidgetKind::ListBox) => (200, 150),
                    Some(WidgetKind::Spacer) => (0, 0),
                    Some(WidgetKind::HLine) => (0, 2),
                    Some(WidgetKind::VLine) => (2, 0),
                    Some(WidgetKind::ProgressBar) => (100, 20),
                    Some(WidgetKind::Slider) => (150, 20),
                    Some(WidgetKind::ScrollBar) => (20, 100),
                    Some(WidgetKind::CheckBox | WidgetKind::RadioButton) => {
                        let qs = QString::from_str(&text);
                        let w = QFontMetrics_horizontalAdvance(fm, &qs, -1) + 20;
                        let h = QFontMetrics_lineSpacing(fm) + 8;
                        (w, h)
                    }
                    _ => {
                        let qs = QString::from_str(&text);
                        let w = QFontMetrics_horizontalAdvance(fm, &qs, -1) + 4;
                        let h = QFontMetrics_lineSpacing(fm) + 4;
                        (w, h)
                    }
                },
                crate::types::QueryKind::MinSizeHint => match kind {
                    Some(WidgetKind::Button) => {
                        let qs = QString::from_str(&text);
                        let w = QFontMetrics_horizontalAdvance(fm, &qs, -1) + 20;
                        let h = QFontMetrics_lineSpacing(fm) + 8;
                        (w, h)
                    }
                    Some(WidgetKind::TextField) => (50, QFontMetrics_lineSpacing(fm) + 12),
                    Some(WidgetKind::Table | WidgetKind::ListBox) => (80, 60),
                    Some(WidgetKind::ScrollBar) => (16, 60),
                    Some(WidgetKind::Spacer) => (0, 0),
                    Some(WidgetKind::HLine) => (0, 2),
                    Some(WidgetKind::VLine) => (2, 0),
                    _ => (40, 20),
                },
            }
        }
    }

    fn install_menu_bar(&mut self, root: EltId, entries: &[crate::menu::MenuBarEntry]) {
        unsafe { menu_bar::install(self, root, entries) }
    }

    fn quit(&mut self) {
        self.quitting = true;
        unsafe { QCoreApplication_quit() };
    }

    fn install_tool_bar(&mut self, root: EltId, config: &crate::toolbar::ToolBarConfig) {
        tool_bar::install(self, root, config);
    }

    fn install_tray_icon(&mut self, root: EltId, config: &crate::tray::TrayIconConfig) {
        tray_icon::install(self, root, config);
    }

    fn install_shortcuts(&mut self, root: EltId, shortcuts: &[crate::shortcut::Shortcut]) {
        for sc in shortcuts {
            let action = sc.action.clone().unwrap_or_default();
            let key_str = sc.key_sequence_string();
            let self_ptr: *mut Qt5Backend = self;
            unsafe {
                let seq = self.alloc_child::<QKeySequence>();
                let seq_str = QString::from_str(&key_str);
                QKeySequence_initFromString(seq, &seq_str, 1); // PortableText
                                                               // The active window: the main window for the main view, the
                                                               // innermost dialog while a modal dialog is running.
                let parent = match self.window_stack.last() {
                    Some(entry) if entry.widget as *mut c_void != self.central => {
                        entry.widget as *mut c_void
                    }
                    _ => self.main_window,
                };
                let qs = self.alloc_child::<QShortcut>();
                // WindowShortcut: fires while the window is active. The default
                // (WidgetShortcut, 0) requires the parent widget itself to hold
                // focus, which a QMainWindow never does — its children do.
                QShortcut_init(
                    qs,
                    seq,
                    parent as *mut QWidget,
                    std::ptr::null(),
                    std::ptr::null(),
                    QT_SHORTCUT_CONTEXT_WINDOW,
                );
                // The shortcut took a copy, so this one has said all it has to say.
                // Nothing parents it — it was never a widget — so it is freed here
                // or never: one per declared shortcut, for the life of the process.
                QKeySequence_destroy(seq);
                cpp_operator_delete(seq as *mut u8);
                connect_shortcut_activated(qs, move || {
                    (&mut *self_ptr).fire_event(root, Event::Shortcut(action.clone()));
                });
            }
        }
    }
}

/// The widget's own Qt size hint, or `None` when Qt has nothing useful to say.
///
/// `SizeHint` is the size a Qt layout gives a widget by default, expanded to
/// the minimum exactly as `QWidgetItem::sizeHint()` does; `MinSizeHint` is the
/// floor it may be shrunk to. Both are virtual, and only classes that really
/// override them export a symbol, so each kind is dispatched to its nearest
/// overriding ancestor. A widget with no Qt layout — every container we build,
/// since this framework positions children itself — reports an invalid hint;
/// callers measure those from their content instead.
unsafe fn native_hint(
    widget: *mut c_void,
    kind: WidgetKind,
    what: crate::types::QueryKind,
) -> Option<(i32, i32)> {
    let w = widget as *const c_void;
    let size_hint = || match kind {
        WidgetKind::Button => Some(QPushButton_sizeHint(w)),
        WidgetKind::Text | WidgetKind::Image | WidgetKind::Hyperlink => Some(QLabel_sizeHint(w)),
        WidgetKind::SelfDrawn => Some(QWidget_sizeHint(w as *const QWidget)),
        WidgetKind::TextField => Some(QLineEdit_sizeHint(w)),
        WidgetKind::Table | WidgetKind::ListBox | WidgetKind::TextArea => {
            Some(QAbstractScrollArea_sizeHint(w))
        }
        WidgetKind::Tree | WidgetKind::RichTextArea => Some(QAbstractScrollArea_sizeHint(w)),
        WidgetKind::ComboBox => Some(QComboBox_sizeHint(w)),
        WidgetKind::CheckBox => Some(QCheckBox_sizeHint(w)),
        WidgetKind::RadioButton => Some(QRadioButton_sizeHint(w)),
        WidgetKind::ProgressBar => Some(QProgressBar_sizeHint(w)),
        WidgetKind::Slider => Some(QSlider_sizeHint(w)),
        WidgetKind::SpinBox => Some(QAbstractSpinBox_sizeHint(w)),
        WidgetKind::DoubleSpinBox | WidgetKind::TimePicker => Some(QAbstractSpinBox_sizeHint(w)),
        WidgetKind::DatePicker => Some(QDateTimeEdit_sizeHint(w)),
        WidgetKind::TabBar => Some(QTabBar_sizeHint(w)),
        WidgetKind::HLine | WidgetKind::VLine => Some(QFrame_sizeHint(w)),
        // Containers, windows and spacers: no Qt layout, no meaningful hint.
        _ => None,
    };
    let min_hint = || match kind {
        WidgetKind::Button => Some(QPushButton_minimumSizeHint(w)),
        WidgetKind::Text | WidgetKind::Image | WidgetKind::Hyperlink => {
            Some(QLabel_minimumSizeHint(w))
        }
        WidgetKind::SelfDrawn => Some(QWidget_minimumSizeHint(w as *const QWidget)),
        WidgetKind::TextField => Some(QLineEdit_minimumSizeHint(w)),
        WidgetKind::Table | WidgetKind::ListBox | WidgetKind::TextArea => {
            Some(QAbstractScrollArea_minimumSizeHint(w))
        }
        WidgetKind::Tree | WidgetKind::RichTextArea => Some(QAbstractScrollArea_minimumSizeHint(w)),
        WidgetKind::ComboBox => Some(QComboBox_minimumSizeHint(w)),
        WidgetKind::CheckBox => Some(QCheckBox_minimumSizeHint(w)),
        WidgetKind::RadioButton => Some(QRadioButton_minimumSizeHint(w)),
        WidgetKind::ProgressBar => Some(QProgressBar_minimumSizeHint(w)),
        WidgetKind::Slider => Some(QSlider_minimumSizeHint(w)),
        WidgetKind::SpinBox | WidgetKind::DatePicker => Some(QAbstractSpinBox_minimumSizeHint(w)),
        WidgetKind::DoubleSpinBox | WidgetKind::TimePicker => {
            Some(QAbstractSpinBox_minimumSizeHint(w))
        }
        WidgetKind::TabBar => Some(QTabBar_minimumSizeHint(w)),
        WidgetKind::GroupBox => Some(QGroupBox_minimumSizeHint(w)),
        _ => None,
    };

    // A QSize with a negative component is Qt's "no hint".
    let valid = |s: Option<QSize>| s.filter(|s| s.w >= 0 && s.h >= 0);

    match what {
        crate::types::QueryKind::SizeHint => {
            let hint = valid(size_hint());
            let min = valid(min_hint());
            match (hint, min) {
                (Some(h), Some(m)) => Some((h.w.max(m.w), h.h.max(m.h))),
                (Some(h), None) => Some((h.w, h.h)),
                (None, Some(m)) => Some((m.w, m.h)),
                (None, None) => None,
            }
        }
        crate::types::QueryKind::MinSizeHint => valid(min_hint()).map(|m| (m.w, m.h)),
    }
}

unsafe fn read_file_string(f: impl FnOnce(*mut QString)) -> Option<PathBuf> {
    let mut ret = MaybeUninit::<QString>::uninit();
    f(ret.as_mut_ptr());
    let ret = ret.assume_init();
    let s = ret.to_string_lossy();
    if s.is_empty() {
        None
    } else {
        Some(PathBuf::from(s))
    }
}

impl Backend for Qt5Backend {
    fn set_event_handler<F>(&mut self, f: F)
    where
        F: FnMut(&mut Self, EltId, Event) + 'static,
    {
        self.event_handler = Some(Box::new(f));
    }

    fn unmask_event(&mut self, _id: EltId, _kind: EventKind) {}

    fn set_window_icon(&mut self, name: &str) {
        unsafe {
            if self.main_window.is_null() {
                return;
            }
            let mut icon = self.make_icon(name);
            QWidget_setWindowIcon(self.main_window as *mut QWidget, &icon);
            QApplication_setWindowIcon(&icon);
            QIcon_destroy(&mut icon);
        }
    }

    fn show_window(&mut self) {
        unsafe {
            if self.main_window.is_null() {
                return;
            }
            if let Some((w, h)) = self.window_size {
                // `window_size` is the content size the layout asked for. A
                // QMainWindow's menu bar lives above the central widget, so add
                // its height to the top-level window's size; otherwise the
                // bottom of the content (including a status bar drawn into a
                // self-drawn widget) is clipped by the menu bar height.
                let extra = {
                    let bar = QMainWindow_menuBar(self.main_window as *const QMainWindow);
                    if bar.is_null() {
                        0
                    } else {
                        let hint = QMenuBar_sizeHint(bar);
                        hint.h.max(0)
                    }
                };
                let sz = QSize { w, h: h + extra };
                QWidget_resize(self.main_window as *mut QWidget, &sz);
            }
            QWidget_show(self.main_window as *mut QWidget);
            // An explicit `focus=` wins; otherwise give a self-drawn input
            // surface initial keyboard focus so typing works without clicking.
            if !self.apply_pending_focus() {
                let first_self_drawn = self
                    .kinds
                    .iter()
                    .find(|(id, kind)| {
                        **kind == WidgetKind::SelfDrawn && self.widgets.contains_key(id)
                    })
                    .and_then(|(id, _)| self.widgets.get(id).copied());
                if let Some(widget) = first_self_drawn {
                    if !widget.is_null() {
                        QWidget_setFocus(widget as *mut QWidget, QT_FOCUS_REASON_OTHER);
                    }
                }
            }
            // On screen now: from here the central widget's real size drives
            // the layout, and its resizes re-run it.
            if let Some(entry) = self.window_stack.first_mut() {
                entry.on_screen = true;
            }
        }
    }

    fn run_event_loop(&mut self) {
        unsafe {
            if self.app.is_null() {
                return;
            }
            loop {
                QCoreApplication_processEvents(0x04);
                if self.wake_state.pending.swap(false, Ordering::SeqCst) {
                    if let Some(rid) = self.root_id {
                        self.fire_event(rid, Event::Tick);
                    }
                }
                if self.quitting {
                    break;
                }
                if !self.main_window.is_null()
                    && !QWidget_isVisibleTo(self.main_window as *const QWidget, std::ptr::null())
                {
                    break;
                }
            }
        }
    }
}

impl Qt5Backend {
    /// Render a hyperlink label as rich text. A callback-only Hyperlink (no
    /// `href=`) still needs an anchor so Qt emits `linkActivated`; `#` is the
    /// inert placeholder the runner does not open.
    unsafe fn update_hyperlink(&self, id: EltId, widget: *mut c_void) {
        let text = self.texts.get(&id).cloned().unwrap_or_default();
        let target = self
            .hrefs
            .get(&id)
            .filter(|href| !href.is_empty())
            .map(String::as_str)
            .unwrap_or("#");
        let color = self
            .colors
            .get(&id)
            .map(|(fg, _)| *fg)
            .filter(|fg| *fg != Color::Inherit)
            .map(hyperlink_css_color);
        let markup = match color {
            Some(color) => format!(
                "<a href=\"{}\" style=\"color:{}\">{}</a>",
                html_escape(target),
                color,
                html_escape(&text)
            ),
            None => format!(
                "<a href=\"{}\">{}</a>",
                html_escape(target),
                html_escape(&text)
            ),
        };
        let qs = QString::from_str(&markup);
        QLabel_setText(widget as *mut QLabel, &qs);
    }

    fn get_text_for_widget(&self, id: EltId) -> String {
        self.texts.get(&id).cloned().unwrap_or_default()
    }

    fn fallback_query(
        &self,
        kind: Option<WidgetKind>,
        text: &str,
        what: crate::types::QueryKind,
    ) -> (i32, i32) {
        match what {
            crate::types::QueryKind::SizeHint => match kind {
                Some(WidgetKind::Button) => (text.len() as i32 * 7 + 20, 28),
                Some(WidgetKind::TextField)
                | Some(WidgetKind::DoubleSpinBox)
                | Some(WidgetKind::TimePicker) => (120, 24),
                Some(WidgetKind::Table) => (200, 150),
                Some(WidgetKind::ScrollBar) => (20, 100),
                Some(WidgetKind::Spacer) => (0, 0),
                Some(WidgetKind::HLine) => (0, 2),
                Some(WidgetKind::VLine) => (2, 0),
                _ => (text.len() as i32 * 7 + 4, 20),
            },
            crate::types::QueryKind::MinSizeHint => match kind {
                Some(WidgetKind::Table) => (80, 60),
                Some(WidgetKind::ScrollBar) => (16, 60),
                Some(WidgetKind::Spacer) => (0, 0),
                Some(WidgetKind::HLine) => (0, 2),
                Some(WidgetKind::VLine) => (2, 0),
                _ => (40, 20),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cell_prefix_is_split_into_its_parts() {
        let markup = parse_cell_markup(
            "\u{1}icon=/tmp/x.png;fg=#2da44e;bg=#f7f7f7;bold=1;align=right;progress=123;disabled=1;rowheight=31\u{2}hello",
        );
        assert_eq!(markup.icon.as_deref(), Some("/tmp/x.png"));
        assert_eq!(
            markup.fg,
            Some(crate::types::Color::Custom(0x2d, 0xa4, 0x4e))
        );
        assert_eq!(
            markup.bg,
            Some(crate::types::Color::Custom(0xf7, 0xf7, 0xf7))
        );
        assert!(markup.bold);
        assert_eq!(markup.align, Some(ALIGN_RIGHT | ALIGN_VCENTER));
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
}

/// Escape the five characters that would otherwise be read as rich-text markup.
fn hyperlink_css_color(color: Color) -> String {
    match color {
        Color::Inherit | Color::Black => "#000000".into(),
        Color::White => "#ffffff".into(),
        Color::Red => "#ff0000".into(),
        Color::Green => "#00ff00".into(),
        Color::Blue => "#0000ff".into(),
        Color::Custom(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
    }
}

fn html_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}
