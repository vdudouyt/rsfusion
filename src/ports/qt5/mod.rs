//! Qt5 native backend for widgetlab.
//!
//! Adapts the command-driven `InboundUpdate` stream to native Qt5 widgets via
//! the raw `qmini` FFI. Each `Create` allocates a native QWidget of the right
//! subclass (parented under the logical parent), each `SetProp` mutates the
//! widget, and each `Destroy` schedules deletion. Native signals (clicked,
//! textChanged, toggled, …) call back through a raw `*mut Qt5Backend` pointer
//! into the installed event handler using the take/call/put pattern.

pub mod qmini;

use qmini::*;
use crate::menu::MenuItem;
use crate::ports::{Backend, MsgBoxKind, Services};
use crate::tree::{EltId, Event, EventKind, InboundUpdate, OutboundUpdate, WidgetKind};
use crate::types::*;
use std::alloc::Layout;
use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::MaybeUninit;
use std::os::raw::{c_char, c_int};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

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
    /// Each table's per-column weights, kept because the widths they stand for have
    /// to be recomputed against a width that changes long after the columns were
    /// declared — on a resize, and on a refill that summons a vertical scrollbar.
    column_weights: HashMap<EltId, Vec<i32>>,
    /// Each table's viewport, so a resize of one can be traced back to its node. The
    /// viewport is a child Qt made, not a widget this port created, so it is in no
    /// other map here.
    table_viewports: Vec<(*mut c_void, EltId)>,
    /// Native widgets placed into table cells, keyed by the child node.
    table_cells: HashMap<EltId, (EltId, usize, usize)>,
    event_handler: Option<Box<dyn FnMut(&mut Qt5Backend, EltId, Event)>>,
    pending_outbound: Vec<OutboundUpdate>,
    suppress_echo: bool,
    argc: Box<c_int>,
    argv: Box<[*mut c_char; 2]>,
    argv_str: Box<[u8]>,
    font_metrics: *mut QFontMetrics,
    window_size: Option<(c_int, c_int)>,
    texts: HashMap<EltId, String>,
    /// Window widgets from the main window outwards, one entry per open dialog.
    /// New widgets are parented to the top entry, and `exec_modal`/`end_modal`
    /// act on it, so nested dialogs unwind in order.
    window_stack: Vec<WindowEntry>,
    /// One shared event filter watching every window for resizes. Owned, not just
    /// pointed at: nothing else can free what it carries.
    resize_filter: Option<EventFilter>,
    wake_state: Arc<WakeState>,
    root_id: Option<EltId>,
    main_window_registered: bool,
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
            colors: HashMap::new(),
            selections: HashMap::new(),
            sel_ranges: HashMap::new(),
            column_weights: HashMap::new(),
            table_viewports: Vec::new(),
            table_cells: HashMap::new(),
            event_handler: None,
            pending_outbound: Vec::new(),
            suppress_echo: false,
            argc: Box::new(1),
            argv: Box::new([std::ptr::null_mut(); 2]),
            argv_str: b"widgetlab\0".to_vec().into_boxed_slice(),
            font_metrics: std::ptr::null_mut(),
            window_size: None,
            texts: HashMap::new(),
            window_stack: Vec::new(),
            resize_filter: None,
            wake_state: Arc::new(WakeState::new()),
            root_id: None,
            main_window_registered: false,
        };
        unsafe { backend.init_qt() };
        if !backend.main_window.is_null() {
            *backend
                .wake_state
                .window
                .lock()
                .expect("qt wake mutex poisoned") = Some(backend.main_window as usize);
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
        let (Some(&widget), Some(weights)) =
            (self.widgets.get(&id), self.column_weights.get(&id))
        else {
            return;
        };
        apply_column_widths(widget as *mut QTableWidget, weights);
    }

    /// Attach one native child widget to a table cell, once the table has enough
    /// rows and columns to name it.
    fn attach_cell_widget(&mut self, table: EltId, child: EltId, row: usize, column: usize) {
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
        let rows = unsafe { QTableWidget_rowCount(table_widget as *const QTableWidget) };
        let columns = unsafe { QTableWidget_columnCount(table_widget as *const QTableWidget) };
        if row < rows as usize && column < columns as usize {
            unsafe {
                QTableWidget_setCellWidget(
                    table_widget as *mut QTableWidget,
                    row as c_int,
                    column as c_int,
                    child_widget as *mut QWidget,
                );
            }
        }
    }

    fn reattach_cells(&mut self, table: EltId) {
        let cells: Vec<(EltId, usize, usize)> = self
            .table_cells
            .iter()
            .filter(|(_, (owner, _, _))| *owner == table)
            .map(|(child, (_, row, column))| (*child, *row, *column))
            .collect();
        for (child, row, column) in cells {
            self.attach_cell_widget(table, child, row, column);
        }
    }

    fn detach_cells(&mut self, table: EltId) {
        let Some(&table_widget) = self.widgets.get(&table) else {
            return;
        };
        if table_widget.is_null() {
            return;
        }
        let cells: Vec<(usize, usize)> = self
            .table_cells
            .iter()
            .filter(|(_, (owner, _, _))| *owner == table)
            .map(|(_, (_, row, column))| (*row, *column))
            .collect();
        for (row, column) in cells {
            unsafe {
                QTableWidget_setCellWidget(
                    table_widget as *mut QTableWidget,
                    row as c_int,
                    column as c_int,
                    std::ptr::null_mut(),
                );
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
                    make_event_filter(move |watched, event_type| {
                        if event_type != QT_EVENT_RESIZE {
                            return;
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
                            return;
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

    fn fm(&self) -> *const QFontMetrics {
        self.font_metrics as *const QFontMetrics
    }

    unsafe fn create_widget(&mut self, id: EltId, parent: Option<EltId>, kind: WidgetKind) {
        if kind == WidgetKind::Window {
            if !self.main_window_registered {
                // Main window — use existing central widget
                self.main_window_registered = true;
                self.widgets.insert(id, self.central);
                self.kinds.insert(id, kind);
                // The main window is put on screen by `run_event_loop`.
                self.window_stack.push(WindowEntry {
                    widget: self.central as *mut QWidget,
                    on_screen: false,
                });
                self.watch_resizes(self.central);
            } else {
                // Dialog window — a real QDialog, parented to the main window so
                // Qt centers it there. Deliberately NOT shown here: its children
                // are created by later updates in this same stream, and a child
                // added under an already-visible parent stays hidden. `exec_modal`
                // shows it once the tree is fully built.
                let dialog = self.alloc_child::<QDialog>();
                QDialog_init(dialog, self.main_window as *mut QWidget, 0);
                QWidget_setWindowModality(dialog as *mut QWidget, 2); // ApplicationModal
                self.widgets.insert(id, dialog as *mut c_void);
                self.kinds.insert(id, kind);
                self.window_stack.push(WindowEntry {
                    widget: dialog as *mut QWidget,
                    on_screen: false,
                });
                self.watch_resizes(dialog as *mut c_void);
            }
            return;
        }

        let self_ptr: *mut Qt5Backend = self;
        let native_parent = self.native_parent(parent);

        let widget: *mut c_void = match kind {
            WidgetKind::Window => unreachable!(),
            WidgetKind::Container => {
                let w = self.alloc_child::<QWidget>();
                QWidget_init(w, native_parent, 0);
                w as *mut c_void
            }
            WidgetKind::Button => {
                let empty = QString::from_str("");
                let btn = self.alloc_child::<QPushButton>();
                QPushButton_init(btn, &empty, native_parent);
                connect_clicked(btn, move || {
                    if (*self_ptr).suppress_echo {
                        return;
                    }
                    (&mut *self_ptr).fire_event(id, Event::Clicked);
                });
                btn as *mut c_void
            }
            WidgetKind::Text => {
                let empty = QString::from_str("");
                let label = self.alloc_child::<QLabel>();
                QLabel_init(label, &empty, native_parent, 0);
                label as *mut c_void
            }
            WidgetKind::Hyperlink => {
                let empty = QString::from_str("");
                let label = self.alloc_child::<QLabel>();
                QLabel_init(label, &empty, native_parent, 0);
                QLabel_setTextFormat(label, 1);
                QLabel_setOpenExternalLinks(label, true);
                label as *mut c_void
            }
            WidgetKind::TextField => {
                let edit = self.alloc_child::<QLineEdit>();
                QLineEdit_init(edit, native_parent);
                connect_lineedit_text_changed(edit, move || {
                    if (*self_ptr).suppress_echo {
                        return;
                    }
                    let mut qs = MaybeUninit::<QString>::uninit();
                    QLineEdit_text(qs.as_mut_ptr(), edit);
                    let text = qs.assume_init().to_string_lossy();
                    (&mut *self_ptr).fire_event(id, Event::TextChanged(text));
                });
                edit as *mut c_void
            }
            WidgetKind::TextArea => {
                let edit = self.alloc_child::<QPlainTextEdit>();
                QPlainTextEdit_init(edit, native_parent);
                let edit_ptr = edit;
                connect_text_changed(edit, move || {
                    if (*self_ptr).suppress_echo {
                        return;
                    }
                    let text = plain_text_edit_text(edit_ptr);
                    (&mut *self_ptr).fire_event(id, Event::TextChanged(text));
                });
                edit as *mut c_void
            }
            WidgetKind::Table => {
                let table = self.alloc_child::<QTableWidget>();
                QTableWidget_init(table, 0, 0, native_parent);
                QAbstractItemView_setEditTriggers(table as *mut c_void, 0);
                QAbstractItemView_setSelectionBehavior(table as *mut c_void, 1);
                QAbstractItemView_setSelectionMode(table as *mut c_void, 1);
                QWidget_hide(QTableView_verticalHeader(table) as *mut QWidget);
                // Columns are sized from their declared weights against the width
                // there is (see `apply_column_widths`), so they always come to
                // exactly it — no stretch to add, and nothing to scroll sideways to.
                // The policy is belt to that braces: if Qt ever disagrees by a
                // rounding pixel, the answer is to clip, not to grow a scrollbar.
                QAbstractScrollArea_setHorizontalScrollBarPolicy(table as *mut c_void, 1);
                let hdr = QTableView_horizontalHeader(table);
                QHeaderView_setSectionsClickable(hdr, true);
                // Custom context menu for right-click
                QWidget_setContextMenuPolicy(table as *mut QWidget, 3); // Qt::CustomContextMenu
                connect_cell_pressed(table, move |row, _col| {
                    if (*self_ptr).suppress_echo { return; }
                    (&mut *self_ptr).fire_event(id, Event::RowClicked(row as usize));
                });
                // `itemSelectionChanged` rather than the press above: arrow keys move
                // the selection without pressing a cell, and a model that missed those
                // would answer a keyboard shortcut with the row the user last clicked.
                // The view is SingleSelection + SelectRows, so `currentRow` is the
                // whole selection.
                connect_selection_changed(table, move || {
                    if (*self_ptr).suppress_echo { return; }
                    let row = QTableWidget_currentRow(table);
                    if row < 0 { return; }
                    (&mut *self_ptr).fire_event(id, Event::SelectionChanged(vec![row as usize]));
                });
                connect_cell_double_clicked(table, move |row, _col| {
                    (&mut *self_ptr).fire_event(id, Event::RowDoubleClicked(row as usize));
                });
                connect_custom_context_menu(table as *mut c_void, move |_x, y| {
                    let row = QTableView_rowAt(table as *const c_void, y);
                    (&mut *self_ptr).fire_event(id, Event::RowRightClicked(row as usize));
                });
                // Header click for sorting
                let header = QTableView_horizontalHeader(table);
                connect_section_clicked(header, move |col| {
                    (&mut *self_ptr).fire_event(id, Event::HeaderClicked(col as usize));
                });
                // Watched for its own resizes: the columns are a share of the
                // viewport, and the viewport narrows on its own whenever the rows
                // grow past it and Qt puts a vertical scrollbar in.
                let viewport = QAbstractScrollArea_viewport(table as *const c_void);
                if !viewport.is_null() {
                    self.table_viewports.push((viewport as *mut c_void, id));
                    self.watch_resizes(viewport as *mut c_void);
                }
                table as *mut c_void
            }
            WidgetKind::ComboBox => {
                let combo = self.alloc_child::<QComboBox>();
                QComboBox_init(combo, native_parent);
                connect_combo_index_changed(combo, move |idx| {
                    if (*self_ptr).suppress_echo || idx < 0 {
                        return;
                    }
                    let text = (*self_ptr)
                        .combo_options
                        .get(&id)
                        .and_then(|opts| opts.get(idx as usize))
                        .cloned()
                        .unwrap_or_default();
                    (&mut *self_ptr).fire_event(id, Event::TextChanged(text));
                });
                combo as *mut c_void
            }
            WidgetKind::ListBox => {
                let list = self.alloc_child::<QListWidget>();
                QListWidget_init(list, native_parent);
                connect_list_row_changed(list, move |row| {
                    if (*self_ptr).suppress_echo || row < 0 {
                        return;
                    }
                    (&mut *self_ptr).fire_event(id, Event::SelectionChanged(vec![row as usize]));
                });
                list as *mut c_void
            }
            WidgetKind::CheckBox => {
                let empty = QString::from_str("");
                let check = self.alloc_child::<QCheckBox>();
                QCheckBox_init(check, &empty, native_parent);
                connect_toggled(check, move |checked| {
                    if (*self_ptr).suppress_echo {
                        return;
                    }
                    (&mut *self_ptr).fire_event(id, Event::CheckToggled(checked));
                });
                check as *mut c_void
            }
            WidgetKind::RadioButton => {
                let empty = QString::from_str("");
                let radio = self.alloc_child::<QRadioButton>();
                QRadioButton_init(radio, &empty, native_parent);
                QAbstractButton_setAutoExclusive(radio as *mut c_void, false);
                connect_radio_clicked(radio, move || {
                    if (*self_ptr).suppress_echo {
                        return;
                    }
                    (&mut *self_ptr).fire_event(id, Event::Clicked);
                });
                radio as *mut c_void
            }
            WidgetKind::ProgressBar => {
                let bar = self.alloc_child::<QProgressBar>();
                QProgressBar_init(bar, native_parent);
                QProgressBar_setRange(bar, 0, 100);
                bar as *mut c_void
            }
            WidgetKind::TabBar => {
                let tabs = self.alloc_child::<QTabBar>();
                QTabBar_init(tabs, native_parent);
                connect_tab_changed(tabs, move |idx| {
                    if (*self_ptr).suppress_echo || idx < 0 {
                        return;
                    }
                    (&mut *self_ptr).fire_event(id, Event::TabChanged(idx as usize));
                });
                tabs as *mut c_void
            }
            WidgetKind::Image => {
                let empty = QString::from_str("");
                let label = self.alloc_child::<QLabel>();
                QLabel_init(label, &empty, native_parent, 0);
                label as *mut c_void
            }
            WidgetKind::Slider => {
                let slider = self.alloc_child::<QSlider>();
                QSlider_init(slider, 1, native_parent);
                QAbstractSlider_setRange(slider, 0, 99);
                connect_slider_value_changed(slider, move |v| {
                    if (*self_ptr).suppress_echo {
                        return;
                    }
                    (&mut *self_ptr).fire_event(id, Event::ValueChanged(v as i64));
                });
                slider as *mut c_void
            }
            WidgetKind::SpinBox => {
                let spin = self.alloc_child::<QSpinBox>();
                QSpinBox_init(spin, native_parent);
                QSpinBox_setRange(spin, 0, 99);
                connect_spin_value_changed(spin, move |v| {
                    if (*self_ptr).suppress_echo {
                        return;
                    }
                    (&mut *self_ptr).fire_event(id, Event::ValueChanged(v as i64));
                });
                spin as *mut c_void
            }
            WidgetKind::DatePicker => {
                let edit = self.alloc_child::<QDateEdit>();
                QDateEdit_init(edit, native_parent);
                QDateTimeEdit_setCalendarPopup(edit, true);
                edit as *mut c_void
            }
            WidgetKind::HLine => {
                let frame = self.alloc_child::<QFrame>();
                QFrame_init(frame, native_parent, 0);
                QFrame_setFrameShape(frame, QFRAME_SHAPE_HLINE);
                QFrame_setFrameShadow(frame, QFRAME_SHADOW_SUNKEN);
                frame as *mut c_void
            }
            WidgetKind::Spacer => {
                let w = self.alloc_child::<QWidget>();
                QWidget_init(w, native_parent, 0);
                w as *mut c_void
            }
            WidgetKind::GroupBox => {
                let gb = self.alloc_child::<QGroupBox>();
                QGroupBox_init(gb, native_parent);
                gb as *mut c_void
            }
            WidgetKind::SelfDrawn => {
                let w = self.alloc_child::<QLabel>();
                let empty = QString::from_str("");
                QLabel_init(w, &empty, native_parent, 0);
                w as *mut c_void
            }
        };

        self.widgets.insert(id, widget);
        self.kinds.insert(id, kind);
    }

    unsafe fn apply_prop(&mut self, id: EltId, kind: PropKind, value: PropValue) {
        let Some(&widget_kind) = self.kinds.get(&id) else {
            return;
        };
        let Some(&widget) = self.widgets.get(&id) else {
            return;
        };

        match (kind, value) {
            (PropKind::Text, PropValue::Text(s)) => {
                // Writing the same text back into an editor would move the
                // caret to the end mid-typing, so skip a no-op update.
                let unchanged = self.texts.get(&id) == Some(&s);
                self.texts.insert(id, s.clone());
                if unchanged
                    && matches!(widget_kind, WidgetKind::TextField | WidgetKind::TextArea)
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
                WidgetKind::Text | WidgetKind::Image | WidgetKind::Hyperlink => {
                    let qs = QString::from_str(&s);
                    QLabel_setText(widget as *mut QLabel, &qs);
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
            },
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
            (PropKind::Enabled, PropValue::Bool(_)) => {
                // QWidget::setEnabled has no FFI binding in qmini; accepted but
                // not applied to the native widget.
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
                        let sz = QSize { w: r.width, h: r.height };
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
            (PropKind::Progress, PropValue::Int(v)) => {
                if widget_kind == WidgetKind::ProgressBar {
                    let (lo, hi) = self.ranges.get(&id).copied().unwrap_or((0, 100));
                    QProgressBar_setValue(
                        widget as *mut QProgressBar,
                        v.clamp(lo as i64, hi as i64) as c_int,
                    );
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
                    self.suppress_echo = false;
                }
            }
            // A table's columns travel under the same message as a tab bar's labels,
            // but carry a `[name, weight]` pair each rather than a bare name — the
            // weight is the column's share of the width and has nowhere else to ride.
            (PropKind::Tabs, PropValue::Rows(columns)) => {
                if widget_kind == WidgetKind::Table {
                    self.detach_cells(id);
                    let table = widget as *mut QTableWidget;
                    QTableWidget_setColumnCount(table, columns.len() as c_int);
                    for (i, col) in columns.iter().enumerate() {
                        let item = self.alloc_child::<QTableWidgetItem>();
                        let qs = QString::from_str(col.first().map_or("", String::as_str));
                        QTableWidgetItem_init(item, &qs, 0);
                        QTableWidget_setHorizontalHeaderItem(table, i as c_int, item);
                    }
                    let weights: Vec<i32> = columns
                        .iter()
                        .map(|col| col.get(1).and_then(|w| w.parse().ok()).unwrap_or(1))
                        .collect();
                    self.column_weights.insert(id, weights);
                    self.refit_columns(id);
                    self.reattach_cells(id);
                }
            }
            (PropKind::Rows, PropValue::Rows(rows)) => {
                if widget_kind == WidgetKind::Table {
                    self.detach_cells(id);
                    let table = widget as *mut QTableWidget;
                    // Emptying and refilling the table drops the selection, and Qt
                    // says so through `itemSelectionChanged` — an echo that would
                    // write the leftover current row back over the model that just
                    // asked for these rows.
                    self.suppress_echo = true;
                    QTableWidget_clearContents(table);
                    QTableWidget_setRowCount(table, rows.len() as c_int);
                    for (r, row) in rows.iter().enumerate() {
                        for (c, cell) in row.iter().enumerate() {
                            let item = self.alloc_child::<QTableWidgetItem>();
                            let qs = QString::from_str(cell);
                            QTableWidgetItem_init(item, &qs, 0);
                            QTableWidget_setItem(table, r as c_int, c as c_int, item);
                        }
                    }
                    if let Some(selected) = self.selections.get(&id) {
                        paint_selection(table, selected);
                    }
                    self.suppress_echo = false;
                    self.reattach_cells(id);
                }
            }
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
                if matches!(widget_kind, WidgetKind::Button | WidgetKind::CheckBox | WidgetKind::RadioButton) {
                    let qs = QString::from_str(&name);
                    let mut icon = MaybeUninit::<QIcon>::uninit();
                    QIcon_fromTheme(icon.as_mut_ptr(), &qs);
                    let mut icon = icon.assume_init();
                    QAbstractButton_setIcon(widget as *mut QPushButton, &icon);
                    QIcon_destroy(&mut icon as *mut QIcon);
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
                if kind == PropKind::FgColor { pair.0 = c } else { pair.1 = c }
                let (fg, bg) = *pair;
                apply_widget_colors(widget, fg, bg);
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
                    self.render_canvas(widget as *mut QLabel, w, h, &commands);
                }
            }
            _ => {}
        }
    }
}

impl Qt5Backend {
    unsafe fn render_canvas(&self, label: *mut QLabel, w: i32, h: i32, commands: &[crate::canvas::DrawCommand]) {
        use crate::canvas::DrawCommand;
        use crate::types::Color;
        use std::mem::MaybeUninit;

        // Create QImage
        let img_layout = layout_for::<QImage>();
        let img = std::alloc::alloc_zeroed(img_layout) as *mut QImage;
        QImage_initSized(img, w as c_int, h as c_int, QT_IMAGE_FORMAT_RGBA8888);

        // Fill white
        let mut white = MaybeUninit::<QColor>::uninit();
        QColor_initRgba(white.as_mut_ptr(), 0xFFFFFFFF);
        let white = white.assume_init();
        QImage_fill(img, &white);

        // Create QPainter on QImage
        let painter_layout = layout_for::<QPainter>();
        let painter = std::alloc::alloc_zeroed(painter_layout) as *mut QPainter;
        QPainter_init(painter);
        QPainter_begin(painter, img as *mut c_void);

        let mut fill_color = white;
        let mut stroke_color = MaybeUninit::<QColor>::uninit();
        QColor_initRgba(stroke_color.as_mut_ptr(), 0xFF000000);
        let mut stroke_color = stroke_color.assume_init();

        for cmd in commands {
            match cmd {
                DrawCommand::Clear(c) => {
                    let qc = color_to_qcolor(*c);
                    let r = QRect { x1: 0, y1: 0, x2: w - 1, y2: h - 1 };
                    QPainter_fillRect(painter, &r, &qc);
                }
                DrawCommand::SetColor(c) => {
                    stroke_color = color_to_qcolor(*c);
                    QPainter_setPenColor(painter, &stroke_color);
                }
                DrawCommand::SetFill(c) => {
                    fill_color = color_to_qcolor(*c);
                    let mut brush = MaybeUninit::<QBrush>::uninit();
                    QBrush_initColor(brush.as_mut_ptr(), &fill_color, 1);
                    let mut brush = brush.assume_init();
                    QPainter_setBrush(painter, &brush);
                    QBrush_destroy(&mut brush as *mut QBrush);
                }
                DrawCommand::SetStrokeWidth(_) => {}
                DrawCommand::Line { x1, y1, x2, y2 } => {
                    let line = QLine { x1: *x1 as c_int, y1: *y1 as c_int, x2: *x2 as c_int, y2: *y2 as c_int };
                    QPainter_drawLines(painter, &line, 1);
                }
                DrawCommand::Rect { x, y, w: rw, h: rh, fill } => {
                    let r = QRect { x1: *x as c_int, y1: *y as c_int, x2: (*x + *rw - 1) as c_int, y2: (*y + *rh - 1) as c_int };
                    if *fill {
                        QPainter_fillRect(painter, &r, &fill_color);
                    } else {
                        QPainter_drawRects(painter, &r, 1);
                    }
                }
                DrawCommand::Ellipse { x, y, w: ew, h: eh, fill: _ } => {
                    let r = QRect { x1: *x as c_int, y1: *y as c_int, x2: (*x + *ew - 1) as c_int, y2: (*y + *eh - 1) as c_int };
                    QPainter_drawEllipse(painter, &r);
                }
                DrawCommand::Text { x, y, text } => {
                    let qs = QString::from_str(text);
                    let pos = QPointF { x: *x as f64, y: *y as f64 };
                    QPainter_drawText(painter, &pos, &qs);
                }
            }
        }

        QPainter_end(painter);
        QPainter_destroy(painter);
        std::alloc::dealloc(painter as *mut u8, painter_layout);

        // Convert to QPixmap and set on QLabel
        let mut pix = MaybeUninit::<QPixmap>::uninit();
        QPixmap_fromImage(pix.as_mut_ptr(), img, 0);
        let pix = pix.assume_init();
        QLabel_setPixmap(label, &pix);

        QImage_destroy(img);
        std::alloc::dealloc(img as *mut u8, img_layout);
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
    set_palette_role(pal.as_mut_ptr(), fg, &[6, 0, 8]); // Text, WindowText, ButtonText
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
        // A canvas paints into a QImage, which has no palette to inherit from,
        // so the only thing `Inherit` can mean here is the previous default.
        Color::Inherit | Color::Black => 0xFF000000u32,
        Color::White => 0xFFFFFFFF,
        Color::Red => 0xFFFF0000,
        Color::Green => 0xFF00FF00,
        Color::Blue => 0xFF0000FF,
        Color::Custom(r, g, b) => 0xFF000000 | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32),
    };
    let mut qc = MaybeUninit::<QColor>::uninit();
    unsafe { QColor_initRgba(qc.as_mut_ptr(), rgba); }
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

/// Re-divide the table's width among its columns by `weights`.
///
/// The width divided is the viewport's, not the table's: the viewport is what is left
/// once the frame and the vertical scrollbar have taken theirs, and it is the only
/// number the columns can add up to without one of them being cut off. The table's
/// own width overstates it by a scrollbar exactly when the rows overflow.
///
/// Called from everything that can move either side of that division, so it has to be
/// safe at any time and in any order: it does nothing until there are columns, weights
/// for them, and a viewport with a real width — before the window is on screen there
/// is none, and the resize that gives it one calls back here.
unsafe fn apply_column_widths(table: *mut QTableWidget, weights: &[i32]) {
    let count = QTableWidget_columnCount(table) as usize;
    if count == 0 || weights.len() != count {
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
    for (c, w) in crate::layout::column_widths(weights, usable).into_iter().enumerate() {
        QTableView_setColumnWidth(table, c as c_int, w);
    }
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

impl Services for Qt5Backend {
    fn push_updates(&mut self, updates: Vec<InboundUpdate>) {
        for u in updates {
            match u {
                InboundUpdate::Create { id, parent, kind } => {
                    if self.root_id.is_none() { self.root_id = Some(id); }
                    unsafe { self.create_widget(id, parent, kind) };
                }
                InboundUpdate::Destroy { id } => {
                    // A closing dialog pops off the window stack, so subsequent
                    // widgets are parented to the window underneath it again.
                    if self.kinds.get(&id) == Some(&WidgetKind::Window) {
                        let widget = self.widgets.get(&id).copied().unwrap_or(std::ptr::null_mut());
                        self.window_stack.retain(|e| e.widget as *mut c_void != widget);
                    }
                    if self.kinds.get(&id) == Some(&WidgetKind::Table) {
                        self.table_cells.retain(|_, (owner, _, _)| *owner != id);
                    }
                    if let Some((table, row, column)) = self.table_cells.remove(&id) {
                        if let Some(&table_widget) = self.widgets.get(&table) {
                            if !table_widget.is_null() {
                                unsafe {
                                    QTableWidget_setCellWidget(
                                        table_widget as *mut QTableWidget,
                                        row as c_int,
                                        column as c_int,
                                        std::ptr::null_mut(),
                                    );
                                }
                            }
                        }
                    }
                    if let Some(widget) = self.widgets.remove(&id) {
                        if !widget.is_null() {
                            unsafe {
                                QObject_deleteLater(widget as *mut QWidget);
                            }
                        }
                    }
                    self.kinds.remove(&id);
                    self.texts.remove(&id);
                    self.combo_options.remove(&id);
                    self.ranges.remove(&id);
                    self.colors.remove(&id);
                    self.selections.remove(&id);
                    self.sel_ranges.remove(&id);
                    self.column_weights.remove(&id);
                    self.table_viewports.retain(|&(_, e)| e != id);
                }
                InboundUpdate::SetProp { id, prop: (kind, value) } => {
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

    fn show_context_menu(&mut self, items: &[MenuItem]) -> Option<usize> {
        unsafe {
            let menu_layout = layout_for::<QMenu>();
            let menu = std::alloc::alloc_zeroed(menu_layout) as *mut QMenu;
            QMenu_init(menu, self.main_window as *mut QWidget);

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

    fn query(&self, id: EltId, what: crate::types::QueryKind) -> (i32, i32) {
        let kind = self.kinds.get(&id).copied();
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
                    Some(WidgetKind::TextField | WidgetKind::SpinBox | WidgetKind::DatePicker) => {
                        (150, QFontMetrics_lineSpacing(fm) + 12)
                    }
                    Some(WidgetKind::Table | WidgetKind::ListBox) => (200, 150),
                    Some(WidgetKind::Spacer) => (0, 0),
                    Some(WidgetKind::HLine) => (0, 2),
                    Some(WidgetKind::ProgressBar) => (100, 20),
                    Some(WidgetKind::Slider) => (150, 20),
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
                    Some(WidgetKind::Spacer) => (0, 0),
                    Some(WidgetKind::HLine) => (0, 2),
                    _ => (40, 20),
                },
            }
        }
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
        WidgetKind::Text | WidgetKind::Image | WidgetKind::Hyperlink | WidgetKind::SelfDrawn => {
            Some(QLabel_sizeHint(w))
        }
        WidgetKind::TextField => Some(QLineEdit_sizeHint(w)),
        WidgetKind::Table | WidgetKind::ListBox | WidgetKind::TextArea => {
            Some(QAbstractScrollArea_sizeHint(w))
        }
        WidgetKind::ComboBox => Some(QComboBox_sizeHint(w)),
        WidgetKind::CheckBox => Some(QCheckBox_sizeHint(w)),
        WidgetKind::RadioButton => Some(QRadioButton_sizeHint(w)),
        WidgetKind::ProgressBar => Some(QProgressBar_sizeHint(w)),
        WidgetKind::Slider => Some(QSlider_sizeHint(w)),
        WidgetKind::SpinBox => Some(QAbstractSpinBox_sizeHint(w)),
        WidgetKind::DatePicker => Some(QDateTimeEdit_sizeHint(w)),
        WidgetKind::TabBar => Some(QTabBar_sizeHint(w)),
        WidgetKind::HLine => Some(QFrame_sizeHint(w)),
        // Containers, windows and spacers: no Qt layout, no meaningful hint.
        _ => None,
    };
    let min_hint = || match kind {
        WidgetKind::Button => Some(QPushButton_minimumSizeHint(w)),
        WidgetKind::Text | WidgetKind::Image | WidgetKind::Hyperlink | WidgetKind::SelfDrawn => {
            Some(QLabel_minimumSizeHint(w))
        }
        WidgetKind::TextField => Some(QLineEdit_minimumSizeHint(w)),
        WidgetKind::Table | WidgetKind::ListBox | WidgetKind::TextArea => {
            Some(QAbstractScrollArea_minimumSizeHint(w))
        }
        WidgetKind::ComboBox => Some(QComboBox_minimumSizeHint(w)),
        WidgetKind::CheckBox => Some(QCheckBox_minimumSizeHint(w)),
        WidgetKind::RadioButton => Some(QRadioButton_minimumSizeHint(w)),
        WidgetKind::ProgressBar => Some(QProgressBar_minimumSizeHint(w)),
        WidgetKind::Slider => Some(QSlider_minimumSizeHint(w)),
        WidgetKind::SpinBox | WidgetKind::DatePicker => Some(QAbstractSpinBox_minimumSizeHint(w)),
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

    fn show_window(&mut self) {
        unsafe {
            if self.main_window.is_null() {
                return;
            }
            if let Some((w, h)) = self.window_size {
                let sz = QSize { w, h };
                QWidget_resize(self.main_window as *mut QWidget, &sz);
            }
            QWidget_show(self.main_window as *mut QWidget);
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
                if !self.main_window.is_null() && !QWidget_isVisibleTo(self.main_window as *const QWidget, std::ptr::null()) {
                    break;
                }
            }
        }
    }
}

impl Qt5Backend {
    fn get_text_for_widget(&self, id: EltId) -> String {
        self.texts.get(&id).cloned().unwrap_or_default()
    }

    fn fallback_query(&self, kind: Option<WidgetKind>, text: &str, what: crate::types::QueryKind) -> (i32, i32) {
        match what {
            crate::types::QueryKind::SizeHint => match kind {
                Some(WidgetKind::Button) => (text.len() as i32 * 7 + 20, 28),
                Some(WidgetKind::TextField) => (120, 24),
                Some(WidgetKind::Table) => (200, 150),
                Some(WidgetKind::Spacer) => (0, 0),
                Some(WidgetKind::HLine) => (0, 2),
                _ => (text.len() as i32 * 7 + 4, 20),
            },
            crate::types::QueryKind::MinSizeHint => match kind {
                Some(WidgetKind::Table) => (80, 60),
                Some(WidgetKind::Spacer) => (0, 0),
                _ => (40, 20),
            },
        }
    }
}
