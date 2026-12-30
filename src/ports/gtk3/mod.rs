//! GTK3 native backend for rsfusion.
//!
//! The core owns all layout and sends window-absolute rectangles; every widget
//! is a native GTK3 widget and normally a direct child of the active window's
//! `RsfFixed` content container (flat hierarchy). Splitters own their pane
//! subtree hosts and tables own their clipped cell-widget overlay.
//! `RsfFixed` is a small custom GtkFixed subclass in `gtk_helpers.c` that
//! allocates each child at its exact requested rectangle, including shrinking
//! and 0x0 collapse.
//!
//! Threading is single-threaded. The event loop is a hand-rolled pump over the
//! GLib default main context (never `gtk_main`), and cross-thread wakes post a
//! coalesced idle source that pumps per-tree pending tokens; `Event::Tick` is
//! fired only for the active tree (and only after the main event loop starts).
//!

mod callbacks;
mod chrome;
mod dialogs;
mod ffi;
mod shortcuts;
mod support;
mod widgets;

use crate::menu::MenuItem;
use crate::ports::{Backend, MsgBoxKind, Services};
use crate::tree::{EltId, Event, EventKind, InboundUpdate, OutboundUpdate, WidgetKind};
use crate::types::*;

use ffi::*;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// One open window: the top-level GTK window, its `RsfFixed` content container,
/// and whether it has been put on screen yet.
pub(super) struct WindowEntry {
    pub node: EltId,
    pub window: *mut GtkWidget,
    pub content: *mut GtkWidget,
    pub is_main: bool,
    pub on_screen: bool,
    pub last_size: Option<(i32, i32)>,
    /// Desired dialog content size (from the view layout, not from an echoed
    /// Resized geometry update). Used to size the window around CSD chrome.
    pub desired_content_size: Option<(i32, i32)>,
}

pub(super) struct TrayEntry {
    pub icon: *mut GtkStatusIcon,
    pub menu: *mut GtkWidget,
    pub uses_fallback: bool,
}

struct ModalSession {
    node: EltId,
    window: *mut GtkWidget,
    result: Option<bool>,
}

/// Cross-thread wake state. The GLib source posted by `wake()` is only a
/// no-op wake-up; the UI loop checks the per-tree pending set after every
/// iteration and fires `Event::Tick` for the currently active tree only.
/// This avoids ever touching the backend from another thread.
pub(super) struct WakeState {
    /// Pending wake tokens keyed by the tree they belong to (the raw
    /// `WidgetTree` address, with key 0 denoting "main tree before its pointer
    /// was recorded"). A modal dialog's Tick must not consume the main view's
    /// pending wake, and a main wake must survive until the dialog closes.
    pending: Mutex<HashSet<usize>>,
    /// Canonical key for the main tree, published once `show_window` knows
    /// the active main tree pointer. A waker created before `set_active`
    /// carries key 0 and resolves to this pointer at wake time.
    main_tree: AtomicUsize,
    /// Whether an idle wake source is currently attached to the default main
    /// context. Cleared by the idle callback itself (which carries only a
    /// cloned Arc<WakeState>).
    scheduled: AtomicBool,
    /// Set once the backend starts shutting down; worker threads holding a
    /// cloned Arc must not schedule new idle sources after this point.
    dead: AtomicBool,
    /// Raw pointer to the live backend, valid only while the UI thread is
    /// inside a run and cleared in `Drop` before any backend field is torn
    /// down. The idle callback runs on the UI thread and uses it to pump
    /// Event::Tick even inside nested native GTK loops (GtkDialog, progress
    /// pumping, context menus, clipboard waits).
    hook: AtomicPtr<Gtk3Backend>,
    /// Id of the currently attached idle source, guarded by `source_lock` so
    /// scheduling and Drop-time removal cannot race.
    source_id: Mutex<Option<u32>>,
}

impl WakeState {
    fn new() -> Self {
        Self {
            pending: Mutex::new(HashSet::new()),
            main_tree: AtomicUsize::new(0),
            scheduled: AtomicBool::new(false),
            dead: AtomicBool::new(false),
            hook: AtomicPtr::new(std::ptr::null_mut()),
            source_id: Mutex::new(None),
        }
    }

    pub(super) fn attach_backend(&self, backend: *mut Gtk3Backend) {
        self.dead.store(false, Ordering::SeqCst);
        self.hook.store(backend, Ordering::SeqCst);
    }

    fn canonical_key(&self, key: usize) -> usize {
        if key == 0 {
            let main = self.main_tree.load(Ordering::SeqCst);
            if main != 0 {
                return main;
            }
        }
        key
    }

    fn set_main_tree(&self, key: usize) {
        self.main_tree.store(key, Ordering::SeqCst);
        if key == 0 {
            return;
        }
        if let Ok(mut pending) = self.pending.lock() {
            if pending.remove(&0) {
                pending.insert(key);
            }
        }
    }

    fn mark_pending(&self, key: usize) {
        if self.dead.load(Ordering::SeqCst) {
            return;
        }
        let key = self.canonical_key(key);
        if let Ok(mut pending) = self.pending.lock() {
            pending.insert(key);
        }
    }

    fn has_pending_for(&self, key: usize) -> bool {
        let key = self.canonical_key(key);
        if let Ok(pending) = self.pending.lock() {
            pending.contains(&key) || (key != 0 && pending.contains(&0))
        } else {
            false
        }
    }

    fn take_pending_for(&self, key: usize) -> bool {
        let key = self.canonical_key(key);
        if let Ok(mut pending) = self.pending.lock() {
            if pending.remove(&key) {
                return true;
            }
            if key != 0 && pending.remove(&0) {
                return true;
            }
        }
        false
    }

    fn remove_pending(&self, key: usize) {
        let key = self.canonical_key(key);
        if let Ok(mut pending) = self.pending.lock() {
            pending.remove(&key);
        }
    }

    fn clear_pending(&self) {
        if let Ok(mut pending) = self.pending.lock() {
            pending.clear();
        }
    }

    pub(super) fn detach_and_remove_source(&self) {
        let mut guard = match self.source_id.lock() {
            Ok(g) => g,
            Err(_) => return,
        };
        self.dead.store(true, Ordering::SeqCst);
        self.hook.store(std::ptr::null_mut(), Ordering::SeqCst);
        self.clear_pending();
        self.main_tree.store(0, Ordering::SeqCst);
        self.scheduled.store(false, Ordering::SeqCst);
        if let Some(id) = guard.take() {
            unsafe {
                g_source_remove(id);
            }
        }
    }
}

pub struct Gtk3Backend {
    main_window: *mut GtkWidget,
    main_root: *mut GtkWidget,
    menu_bar_slot: *mut GtkWidget,
    top_area: *mut GtkWidget,
    middle_area: *mut GtkWidget,
    left_area: *mut GtkWidget,
    right_area: *mut GtkWidget,
    bottom_area: *mut GtkWidget,
    main_content: *mut GtkWidget,
    main_menu_bar: *mut GtkWidget,
    main_accel_group: *mut GtkAccelGroup,
    /// Accelerator (keyval, mods) pairs already registered on the main
    /// window, so menu bar / toolbar / tray shortcuts never double-fire.
    accel_keys: HashSet<(u32, u32)>,
    trays: Vec<TrayEntry>,
    window_icon: *mut GdkPixbuf,
    widget_shortcuts: HashMap<EltId, Vec<crate::shortcut::Shortcut>>,
    window_shortcuts: HashMap<usize, Vec<(EltId, Vec<crate::shortcut::Shortcut>)>>,
    modal_stack: Vec<ModalSession>,
    widgets: HashMap<EltId, *mut GtkWidget>,
    kinds: HashMap<EltId, WidgetKind>,
    /// The owning window node for each widget, used to defer destruction of a
    /// dialog until all its child Destroy updates have been processed.
    widget_window: HashMap<EltId, EltId>,
    labels: HashMap<EltId, *mut GtkWidget>,
    texts: HashMap<EltId, String>,
    hrefs: HashMap<EltId, String>,
    colors: HashMap<EltId, (Color, Color)>,
    aligns: HashMap<EltId, String>,
    icon_sizes: HashMap<EltId, i32>,
    icons: HashMap<EltId, String>,
    canvases: HashMap<EltId, (i32, i32, Vec<crate::canvas::DrawCommand>)>,
    options: HashMap<EltId, Vec<String>>,
    selections: HashMap<EltId, Vec<usize>>,
    sel_ranges: HashMap<EltId, SelRange>,
    int_ranges: HashMap<EltId, (i64, i64)>,
    float_ranges: HashMap<EltId, (f64, f64)>,
    /// Raw requested values for range widgets. The displayed value is clamped
    /// to the current bounds, but the requested value survives a Value prop
    /// arriving before Min/Max or a later bounds change.
    requested_int_values: HashMap<EltId, i64>,
    requested_float_values: HashMap<EltId, f64>,
    progress_values: HashMap<EltId, i64>,
    decimals: HashMap<EltId, i32>,
    tab_selected: HashMap<EltId, i64>,
    placeholders: HashMap<EltId, String>,
    visible_flags: HashMap<EltId, bool>,
    /// Widgets whose last geometry was collapsed (0 width/height, e.g. inactive
    /// tab pages and false `rs-if=` subtrees): they cannot be shown until a
    /// positive geometry restores them.
    collapsed: HashMap<EltId, bool>,
    text_areas: HashMap<EltId, *mut GtkWidget>,
    rich_text_areas: HashMap<EltId, *mut GtkWidget>,
    list_views: HashMap<EltId, *mut GtkWidget>,
    date_entries: HashMap<EltId, *mut GtkWidget>,
    date_calendars: HashMap<EltId, *mut GtkWidget>,
    date_popovers: HashMap<EltId, *mut GtkWidget>,
    time_values: HashMap<EltId, (u8, u8, u8)>,
    scroll_bars: HashMap<EltId, widgets::scroll_bar::ScrollBarState>,
    im_contexts: HashMap<EltId, *mut GtkIMContext>,
    self_drawn_preedit: HashMap<EltId, String>,
    self_drawn_modifiers: HashMap<EltId, crate::input::InputModifiers>,
    self_drawn_pressed: HashMap<EltId, Vec<u32>>,
    splitter: widgets::splitter::SplitterSupport,
    radio_dummies: HashMap<EltId, *mut GtkWidget>,
    self_drawn_order: Vec<EltId>,
    default_buttons: HashMap<usize, EltId>,
    tables: HashMap<EltId, widgets::table::TableState>,
    trees: HashMap<EltId, widgets::tree::TreeState>,
    /// Native widgets placed into table cells, keyed by the cell child node.
    table_cells: HashMap<EltId, (EltId, usize, usize)>,
    window_stack: Vec<WindowEntry>,
    zombie_windows: Vec<(*mut GtkWidget, EltId)>,
    event_handler: Option<Box<dyn FnMut(&mut Gtk3Backend, EltId, Event)>>,
    /// Active trees captured around each `fire_event` dispatch. A wake that
    /// arrives while the active tree is still being dispatched belongs to an
    /// outer controller callback holding that view's state (for example a
    /// progress dialog or native dialog pumping inside the callback), so
    /// `pump_tick` must leave it pending until the callback returns.
    dispatch_trees: Vec<Option<*mut crate::tree::WidgetTree>>,
    pending_outbound: Vec<OutboundUpdate>,
    suppress_echo: bool,
    pending_focus: Option<EltId>,
    window_size: Option<(i32, i32)>,
    main_content_size: Option<(i32, i32)>,
    main_content_node: Option<EltId>,
    main_on_screen: bool,
    main_signals_connected: bool,
    /// The main view's tree pointer, recorded at `show_window` (startup) before
    /// any GLib loop can run. Used to gate main-tree Ticks until the event loop
    /// starts and to route the main waker's pending wake token.
    main_tree: Option<*mut crate::tree::WidgetTree>,
    /// Set once `run_event_loop` begins. Main-tree Ticks are deferred while
    /// false, so `oninit` (and any progress/native-dialog loop it pumps) cannot
    /// drain worker messages into a borrowed controller state.
    event_loop_started: bool,
    wake_state: Arc<WakeState>,
    root_id: Option<EltId>,
    quitting: bool,
    snapshot_path: Option<PathBuf>,
    snapshot_delay_ms: u32,
    snapshot_source: Option<u32>,
    dropping: bool,
}

impl Gtk3Backend {
    pub fn new() -> Self {
        unsafe {
            gtk_init(std::ptr::null_mut(), std::ptr::null_mut());
            rsf_gtk_theme_init();
        }
        let main_window = unsafe { gtk_window_new(GTK_WINDOW_TOPLEVEL) };
        let main_root = unsafe { gtk_box_new(GTK_ORIENTATION_VERTICAL, 0) };
        let menu_bar_slot = unsafe { gtk_box_new(GTK_ORIENTATION_VERTICAL, 0) };
        let top_area = unsafe { gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 0) };
        let middle_area = unsafe { gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 0) };
        let left_area = unsafe { gtk_box_new(GTK_ORIENTATION_VERTICAL, 0) };
        let right_area = unsafe { gtk_box_new(GTK_ORIENTATION_VERTICAL, 0) };
        let bottom_area = unsafe { gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 0) };
        let main_content = unsafe { rsf_fixed_new() };
        unsafe {
            gtk_box_pack_start(main_root, menu_bar_slot, 0, 1, 0);
            gtk_box_pack_start(main_root, top_area, 0, 1, 0);
            gtk_box_pack_start(main_root, middle_area, 1, 1, 0);
            gtk_box_pack_start(main_root, bottom_area, 0, 1, 0);
            gtk_box_pack_start(middle_area, left_area, 0, 1, 0);
            gtk_box_pack_start(middle_area, main_content, 1, 1, 0);
            gtk_box_pack_start(middle_area, right_area, 0, 1, 0);
            gtk_container_add(main_window, main_root);
            gtk_widget_show(main_root);
            gtk_widget_show(middle_area);
            gtk_widget_show(left_area);
            gtk_widget_show(right_area);
            gtk_widget_show(main_content);
        }
        let backend = Gtk3Backend {
            main_window,
            main_root,
            menu_bar_slot,
            top_area,
            middle_area,
            left_area,
            right_area,
            bottom_area,
            main_content,
            main_menu_bar: std::ptr::null_mut(),
            main_accel_group: std::ptr::null_mut(),
            accel_keys: HashSet::new(),
            trays: Vec::new(),
            window_icon: std::ptr::null_mut(),
            widget_shortcuts: HashMap::new(),
            window_shortcuts: HashMap::new(),
            modal_stack: Vec::new(),
            widgets: HashMap::new(),
            kinds: HashMap::new(),
            widget_window: HashMap::new(),
            labels: HashMap::new(),
            texts: HashMap::new(),
            hrefs: HashMap::new(),
            colors: HashMap::new(),
            aligns: HashMap::new(),
            icon_sizes: HashMap::new(),
            icons: HashMap::new(),
            canvases: HashMap::new(),
            options: HashMap::new(),
            selections: HashMap::new(),
            sel_ranges: HashMap::new(),
            int_ranges: HashMap::new(),
            float_ranges: HashMap::new(),
            requested_int_values: HashMap::new(),
            requested_float_values: HashMap::new(),
            progress_values: HashMap::new(),
            decimals: HashMap::new(),
            tab_selected: HashMap::new(),
            placeholders: HashMap::new(),
            visible_flags: HashMap::new(),
            collapsed: HashMap::new(),
            text_areas: HashMap::new(),
            rich_text_areas: HashMap::new(),
            list_views: HashMap::new(),
            date_entries: HashMap::new(),
            date_calendars: HashMap::new(),
            date_popovers: HashMap::new(),
            time_values: HashMap::new(),
            scroll_bars: HashMap::new(),
            im_contexts: HashMap::new(),
            self_drawn_preedit: HashMap::new(),
            self_drawn_modifiers: HashMap::new(),
            self_drawn_pressed: HashMap::new(),
            splitter: widgets::splitter::SplitterSupport::default(),
            radio_dummies: HashMap::new(),
            self_drawn_order: Vec::new(),
            default_buttons: HashMap::new(),
            tables: HashMap::new(),
            trees: HashMap::new(),
            table_cells: HashMap::new(),
            window_stack: Vec::new(),
            zombie_windows: Vec::new(),
            event_handler: None,
            dispatch_trees: Vec::new(),
            pending_outbound: Vec::new(),
            suppress_echo: false,
            pending_focus: None,
            window_size: None,
            main_content_size: None,
            main_content_node: None,
            main_on_screen: false,
            main_signals_connected: false,
            main_tree: None,
            event_loop_started: false,
            wake_state: Arc::new(WakeState::new()),
            root_id: None,
            quitting: false,
            snapshot_path: support::snapshot_path(),
            snapshot_delay_ms: support::snapshot_delay_ms(),
            snapshot_source: None,
            dropping: false,
        };
        backend
    }

    pub(super) unsafe fn ensure_main_signals(&mut self) {
        if self.main_signals_connected {
            return;
        }
        self.main_signals_connected = true;
        let self_ptr = self as *mut Gtk3Backend;
        self.wake_state.attach_backend(self_ptr);
        // Connect from the backend's final location (show_window is called
        // after run_with has settled the backend on its stack slot), so the
        // signal contexts never hold a pointer to a moved struct.
        let self_ptr = self as *mut Gtk3Backend;
        callbacks::connect_window_signals(self.main_window, self_ptr, true, None);
        callbacks::connect_main_content_signals(self.main_content, self_ptr);
        shortcuts::attach_window_controller(self_ptr, self.main_window);
    }

    fn is_rootless_main_root(&self, id: EltId) -> bool {
        self.root_id == Some(id) && self.main_content_node.is_none()
    }

    fn native_parent(&self) -> *mut GtkWidget {
        self.window_stack
            .last()
            .map(|e| e.content)
            .unwrap_or(self.main_content)
    }

    fn record_main_tree(&mut self) {
        if self.main_tree.is_none() {
            if let Some(tree) = crate::ports::active::active_tree_opt() {
                self.main_tree = Some(tree);
                self.wake_state.set_main_tree(tree as usize);
            }
        }
    }

    fn is_main_tree(&self, tree: *mut crate::tree::WidgetTree) -> bool {
        match self.main_tree {
            Some(main) => main == tree,
            None => true,
        }
    }

    /// The active tree pointer if it may receive an `Event::Tick` right now:
    /// it must not be in the middle of its own `fire_event` dispatch, and the
    /// main tree must wait until `run_event_loop` has begun (so `oninit` and
    /// nested progress/native-dialog loops cannot re-enter borrowed state).
    fn active_tree_ready_for_tick(&self) -> Option<*mut crate::tree::WidgetTree> {
        let active = crate::ports::active::active_tree_opt()?;
        if self.is_main_tree(active) && !self.event_loop_started {
            return None;
        }
        if self
            .dispatch_trees
            .iter()
            .any(|entry| *entry == Some(active))
        {
            return None;
        }
        Some(active)
    }

    fn finish_event_dispatch(&mut self) {
        self.dispatch_trees.pop();
        if let Some(active) = self.active_tree_ready_for_tick() {
            if self.wake_state.has_pending_for(active as usize) {
                // The outer callback returned (or switched to a safe tree); make
                // sure a sleeping nested/main loop wakes up to deliver the queued
                // notification promptly.
                self.schedule_wake_source();
            }
        }
    }

    pub fn fire_event(&mut self, id: EltId, event: Event) {
        let Some(handler) = self.event_handler.as_mut() else {
            return;
        };
        let handler: *mut Box<dyn FnMut(&mut Gtk3Backend, EltId, Event)> = handler;
        let active_tree = crate::ports::active::active_tree_opt();
        self.dispatch_trees.push(active_tree);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
            (*handler)(self, id, event);
        }));
        self.finish_event_dispatch();
        if let Err(payload) = result {
            std::panic::resume_unwind(payload);
        }
    }

    pub(super) fn handle_content_allocated(&mut self, node: EltId, w: i32, h: i32) {
        if w <= 0 || h <= 0 {
            return;
        }
        let mut fire = false;
        if let Some(entry) = self.window_stack.iter_mut().find(|e| e.node == node) {
            let size = (w, h);
            if entry.last_size != Some(size) {
                entry.last_size = Some(size);
                if entry.on_screen {
                    fire = true;
                }
            }
        }
        if fire && !self.dropping {
            self.fire_event(node, Event::Resized);
        }
    }

    pub(super) fn handle_main_content_allocated(&mut self, w: i32, h: i32) {
        if w <= 0 || h <= 0 {
            return;
        }
        let size = (w, h);
        if self.main_content_size == Some(size) {
            return;
        }
        self.main_content_size = Some(size);
        if let Some(node) = self.main_content_node {
            if let Some(entry) = self.window_stack.iter_mut().find(|e| e.node == node) {
                entry.last_size = Some(size);
                if entry.on_screen && !self.dropping {
                    self.fire_event(node, Event::Resized);
                }
            }
        } else if let Some(root) = self.root_id {
            if self.main_on_screen && !self.dropping {
                self.fire_event(root, Event::Resized);
            }
        }
    }

    fn widget_focusable(&self, id: EltId, widget: *mut GtkWidget) -> bool {
        if widget.is_null()
            || self.dropping
            || self.collapsed.get(&id).copied().unwrap_or(false)
            || !self.visible_flags.get(&id).copied().unwrap_or(true)
        {
            return false;
        }
        unsafe {
            gtk_widget_get_visible(widget) != 0
                && gtk_widget_get_mapped(widget) != 0
                && gtk_widget_get_allocated_width(widget) > 0
                && gtk_widget_get_allocated_height(widget) > 0
        }
    }

    fn apply_pending_focus(&mut self) -> bool {
        let Some(id) = self.pending_focus else {
            return false;
        };
        let Some(&widget) = self.widgets.get(&id) else {
            // The target was destroyed before it could be focused.
            self.pending_focus = None;
            return false;
        };
        if !self.widget_focusable(id, widget) {
            // Keep the request pending; a later map/geometry pass can apply it.
            return false;
        }
        self.pending_focus = None;
        unsafe {
            let target = widgets::focus_target(self, id, widget);
            gtk_widget_grab_focus(target);
        }
        true
    }

    pub(super) fn apply_initial_focus(&mut self) {
        if self.apply_pending_focus() {
            return;
        }
        let first_self_drawn = self
            .self_drawn_order
            .iter()
            .copied()
            .find(|id| self.widgets.contains_key(id));
        if let Some(id) = first_self_drawn {
            if let Some(&widget) = self.widgets.get(&id) {
                if self.widget_focusable(id, widget) {
                    unsafe {
                        let target = widgets::focus_target(self, id, widget);
                        gtk_widget_grab_focus(target);
                    }
                }
            }
        }
    }

    unsafe fn create_widget(&mut self, id: EltId, parent: Option<EltId>, kind: WidgetKind) {
        if kind == WidgetKind::Window {
            widgets::create_window(self, id);
            return;
        }
        let self_ptr: *mut Gtk3Backend = self;
        let native_parent = self.native_parent();
        let widget = widgets::create(self, self_ptr, id, kind);
        if widget.is_null() {
            return;
        }
        self.widgets.insert(id, widget);
        self.kinds.insert(id, kind);
        if let Some(top) = self.window_stack.last() {
            self.widget_window.insert(id, top.node);
        }
        let mut adopted = false;
        if let Some(parent_id) = parent {
            widgets::splitter::record_logical_parent(self, id, parent_id);
            if self.kinds.get(&parent_id) == Some(&WidgetKind::Splitter) {
                adopted = widgets::splitter::adopt(self, parent_id, id, widget);
            } else if let Some(pane) = widgets::splitter::pane_owner_for(self, parent_id) {
                adopted = widgets::splitter::attach_descendant(self, id, pane, widget);
            }
        }
        if !adopted {
            rsf_fixed_add(native_parent, widget);
        }
        // GTK widgets start hidden; mark them visible now so their window's
        // map/show pass reveals them, while an explicit Visible=false prop can
        // still hide them later.
        gtk_widget_show_all(widget);
        if self.table_cells.contains_key(&id) {
            widgets::table::attach_pending_cell(self, id);
        }
        if matches!(
            kind,
            WidgetKind::Button
                | WidgetKind::CheckBox
                | WidgetKind::RadioButton
                | WidgetKind::Hyperlink
                | WidgetKind::TextField
                | WidgetKind::TextArea
                | WidgetKind::ComboBox
                | WidgetKind::ListBox
                | WidgetKind::Table
                | WidgetKind::Tree
                | WidgetKind::Slider
                | WidgetKind::SpinBox
                | WidgetKind::DoubleSpinBox
                | WidgetKind::DatePicker
                | WidgetKind::TimePicker
                | WidgetKind::TabBar
                | WidgetKind::ScrollBar
                | WidgetKind::RichTextArea
        ) {
            gtk_widget_set_can_focus(widget, 1);
        }
    }

    unsafe fn apply_widget_colors(
        &self,
        id: EltId,
        widget_kind: WidgetKind,
        widget: *mut GtkWidget,
        fg: Color,
        bg: Color,
    ) {
        let resolved_fg = support::effective_fg(fg, bg);
        match widget_kind {
            WidgetKind::Text => {
                if let Some(&label) = self.labels.get(&id) {
                    support::set_label_fg(label, resolved_fg);
                }
                support::set_widget_colors(widget, Color::Inherit, bg);
            }
            WidgetKind::Image | WidgetKind::Hyperlink => {
                support::set_label_fg(widget, resolved_fg);
                support::set_widget_colors(widget, Color::Inherit, bg);
            }
            WidgetKind::TextArea => {
                support::set_widget_colors(widget, resolved_fg, bg);
                if let Some(&view) = self.text_areas.get(&id) {
                    support::set_widget_colors(view, resolved_fg, bg);
                }
            }
            WidgetKind::RichTextArea => {
                support::set_widget_colors(widget, resolved_fg, bg);
                if let Some(&view) = self.rich_text_areas.get(&id) {
                    support::set_widget_colors(view, resolved_fg, bg);
                }
            }
            WidgetKind::ListBox => {
                support::set_widget_colors(widget, resolved_fg, bg);
                if let Some(&view) = self.list_views.get(&id) {
                    support::set_widget_colors(view, resolved_fg, bg);
                    if bg != Color::Inherit {
                        // The old widget-level override colors every state
                        // uniformly; restore a distinct selected-row color so
                        // selection remains visible in a colored list.
                        let theme = crate::theme::cached_shared();
                        let sel_bg = theme.palette.selection;
                        let sel_fg = if fg == Color::Inherit {
                            theme.palette.foreground
                        } else {
                            fg
                        };
                        let (fr, fgg, fb) = support::color_rgb(sel_fg).unwrap_or((0, 0, 0));
                        let (br, bgg, bb) = support::color_rgb(sel_bg).unwrap_or((0, 0, 0));
                        rsf_gtk_widget_set_selected_colors(
                            view,
                            1,
                            fr as i32,
                            fgg as i32,
                            fb as i32,
                            1,
                            br as i32,
                            bgg as i32,
                            bb as i32,
                        );
                    } else {
                        rsf_gtk_widget_set_selected_colors(view, 0, 0, 0, 0, 0, 0, 0, 0);
                    }
                }
            }
            WidgetKind::ComboBox => {
                support::set_widget_colors(widget, resolved_fg, bg);
                let child = gtk_bin_get_child(widget);
                if !child.is_null() {
                    support::set_widget_colors(child, resolved_fg, bg);
                }
            }
            WidgetKind::DatePicker => {
                support::set_widget_colors(widget, resolved_fg, bg);
                if let Some(&entry) = self.date_entries.get(&id) {
                    support::set_widget_colors(entry, resolved_fg, bg);
                }
                if let Some(&calendar) = self.date_calendars.get(&id) {
                    support::set_widget_colors(calendar, resolved_fg, bg);
                }
            }
            WidgetKind::Table | WidgetKind::Tree => {
                // Cell colors are applied through the rendered model; keep
                // the outer control otherwise theme-colored.
                support::set_widget_colors(widget, Color::Inherit, bg);
            }
            _ => support::set_widget_colors(widget, resolved_fg, bg),
        }
    }

    unsafe fn apply_prop(&mut self, id: EltId, kind: PropKind, value: PropValue) {
        let Some(&widget_kind) = self.kinds.get(&id) else {
            return;
        };
        let Some(&widget) = self.widgets.get(&id) else {
            return;
        };

        let handled = match widget_kind {
            WidgetKind::Button => widgets::button::apply(self, id, widget, kind, &value),
            WidgetKind::CheckBox => widgets::check_box::apply(self, id, widget, kind, &value),
            WidgetKind::RadioButton => widgets::radio_button::apply(self, id, widget, kind, &value),
            WidgetKind::Image => widgets::image::apply(self, id, widget, kind, &value),
            WidgetKind::Splitter => widgets::splitter::apply(self, id, widget, kind, &value),
            WidgetKind::TextField => widgets::text_field::apply(self, id, widget, kind, &value),
            WidgetKind::TextArea => widgets::text_area::apply(self, id, widget, kind, &value),
            WidgetKind::RichTextArea => {
                widgets::rich_text_area::apply(self, id, widget, kind, &value)
            }
            WidgetKind::ComboBox => widgets::combo_box::apply(self, id, widget, kind, &value),
            WidgetKind::ListBox => widgets::list_box::apply(self, id, widget, kind, &value),
            WidgetKind::Slider => widgets::slider::apply(self, id, widget, kind, &value),
            WidgetKind::SpinBox => widgets::spin_box::apply(self, id, widget, kind, &value),
            WidgetKind::DoubleSpinBox => {
                widgets::double_spin_box::apply(self, id, widget, kind, &value)
            }
            WidgetKind::ProgressBar => widgets::progress_bar::apply(self, id, widget, kind, &value),
            WidgetKind::ScrollBar => widgets::scroll_bar::apply(self, id, widget, kind, &value),
            WidgetKind::TabBar => widgets::tab_bar::apply(self, id, widget, kind, &value),
            WidgetKind::DatePicker => widgets::date_picker::apply(kind, &value),
            WidgetKind::TimePicker => widgets::time_picker::apply(kind, &value),
            WidgetKind::GroupBox => widgets::group_box::apply(kind, &value),
            WidgetKind::Table => widgets::table::apply(self, id, widget, kind, &value),
            WidgetKind::Tree => widgets::tree::apply(self, id, widget, kind, &value),
            _ => false,
        };
        if handled {
            return;
        }

        match (kind, value) {
            (PropKind::Text, PropValue::Text(s)) => match widget_kind {
                WidgetKind::DatePicker => {
                    widgets::date_picker::set_text(self, id, widget, &s);
                }
                WidgetKind::TimePicker => {
                    widgets::time_picker::set_text(self, id, widget, &s);
                }
                WidgetKind::Image => {
                    // The `<Image>` text prop names an embedded icon/fallback
                    // label, not editable text; reuse the generic icon-name
                    // cache and skip unchanged rebuilds.
                    if self.icons.get(&id) == Some(&s) {
                        return;
                    }
                    self.icons.insert(id, s.clone());
                    widgets::image::set_text(self, id, widget, &s);
                }
                _ => {
                    // Same text means same widget state. Skipping unchanged
                    // writes also preserves the caret in editable fields
                    // during echo/model round-trips.
                    if self.texts.get(&id) == Some(&s) {
                        return;
                    }
                    self.texts.insert(id, s.clone());
                    match widget_kind {
                        WidgetKind::Button
                        | WidgetKind::CheckBox
                        | WidgetKind::RadioButton
                        | WidgetKind::Hyperlink => {
                            let c = support::cstring(&s);
                            gtk_button_set_label(widget, c.as_ptr());
                        }
                        WidgetKind::Text => {
                            widgets::text::set_text(self, id, &s);
                        }
                        WidgetKind::TextField => {
                            widgets::text_field::set_text(self, id, widget, &s);
                        }
                        WidgetKind::TextArea => {
                            widgets::text_area::set_text(self, id, widget, &s);
                        }
                        WidgetKind::ComboBox => {
                            widgets::combo_box::set_text(self, id, widget, &s);
                        }
                        _ => {}
                    }
                }
            },
            (PropKind::Href, PropValue::Text(url)) => {
                self.hrefs.insert(id, url.clone());
                if widget_kind == WidgetKind::Hyperlink {
                    let uri = if url.is_empty() { "#".to_string() } else { url };
                    let c = support::cstring(&uri);
                    gtk_link_button_set_uri(widget, c.as_ptr());
                }
            }
            (PropKind::Title, PropValue::Text(title)) => match widget_kind {
                WidgetKind::Window => {
                    let c = support::cstring(&title);
                    gtk_window_set_title(widget, c.as_ptr());
                }
                WidgetKind::GroupBox => {
                    widgets::group_box::set_title(widget, &title);
                }
                _ => {}
            },
            (PropKind::Placeholder, PropValue::Text(_)) => {}
            (PropKind::Enabled, PropValue::Bool(enabled)) => {
                gtk_widget_set_sensitive(widget, if enabled { 1 } else { 0 });
            }
            (PropKind::Visible, PropValue::Bool(visible)) => {
                self.visible_flags.insert(id, visible);
                if visible {
                    // A hidden condition subtree receives a 0x0 Geometry
                    // update from the core; clear the collapsed mark now so
                    // GTK reports its real preferred size to the next layout
                    // pass instead of the 0x0 preferred size of a hidden
                    // widget.
                    self.collapsed.remove(&id);
                    gtk_widget_show(widget);
                } else {
                    gtk_widget_hide(widget);
                    let parent = gtk_widget_get_parent(widget);
                    if !parent.is_null() {
                        gtk_widget_queue_draw(parent);
                    }
                }
                if widget_kind != WidgetKind::Window
                    && widgets::splitter::is_pane(self, id)
                {
                    widgets::splitter::set_pane_visible(self, id, visible);
                }
            }
            (PropKind::Checked, PropValue::Bool(checked)) => match widget_kind {
                WidgetKind::CheckBox => {
                    let previous = self.suppress_echo;
                    self.suppress_echo = true;
                    gtk_toggle_button_set_active(widget, if checked { 1 } else { 0 });
                    self.suppress_echo = previous;
                }
                WidgetKind::RadioButton => {
                    let previous = self.suppress_echo;
                    self.suppress_echo = true;
                    if checked {
                        gtk_toggle_button_set_active(widget, 1);
                    } else if let Some(&dummy) = self.radio_dummies.get(&id) {
                        if !dummy.is_null() {
                            gtk_toggle_button_set_active(dummy, 1);
                        }
                    }
                    self.suppress_echo = previous;
                }
                _ => {}
            },
            (PropKind::Geometry, PropValue::Rect(r)) => {
                if widgets::table::is_cell_child(self, id) {
                    // Cell widgets are positioned by the table overlay, not
                    // by the flat content container.
                    return;
                }
                if widget_kind == WidgetKind::Window {
                    let w = r.width.max(1);
                    let h = r.height.max(1);
                    if let Some(pos) = self.window_stack.iter().position(|e| e.node == id) {
                        let entry = &self.window_stack[pos];
                        let window = entry.window;
                        let content = entry.content;
                        let is_main = entry.is_main;
                        let on_screen = entry.on_screen;
                        if is_main {
                            self.window_size = Some((w, h));
                            let (target_w, target_h) = self.main_outer_size(w, h);
                            if window.is_null() {
                            } else if !on_screen {
                                gtk_window_set_default_size(window, target_w, target_h);
                            } else if !content.is_null() {
                                let cw = gtk_widget_get_allocated_width(content);
                                let ch = gtk_widget_get_allocated_height(content);
                                if cw != w || ch != h {
                                    let ww = gtk_widget_get_allocated_width(window);
                                    let wh = gtk_widget_get_allocated_height(window);
                                    if ww != target_w || wh != target_h {
                                        gtk_window_resize(window, target_w, target_h);
                                    }
                                }
                            }
                        } else {
                            // A Resized flush echoes the actual allocated content
                            // size back as root Geometry. Don't let that overwrite
                            // the dialog's declared size, or CSD compensation would
                            // shrink the dialog to fit its own (wrong) chrome.
                            let content_w = if content.is_null() {
                                0
                            } else {
                                gtk_widget_get_allocated_width(content)
                            };
                            let content_h = if content.is_null() {
                                0
                            } else {
                                gtk_widget_get_allocated_height(content)
                            };
                            let echo = on_screen && content_w == w && content_h == h;
                            if !echo {
                                self.window_stack[pos].desired_content_size = Some((w, h));
                            }
                            if window.is_null() {
                            } else if !on_screen {
                                gtk_window_set_default_size(window, w, h);
                            } else if !echo && !content.is_null() {
                                // gtk_window_resize takes content dimensions and
                                // GTK adds CSD shadow/titlebar itself; adding the
                                // window/content allocation delta here double
                                // counted the chrome and made dialogs too big.
                                gtk_window_resize(window, w, h);
                            }
                        }
                    }
                } else {
                    if self.is_rootless_main_root(id) && r.width > 0 && r.height > 0 {
                        // A rootless view's root Geometry is the full content
                        // area requested by the layout. Size the main window
                        // around it (hugging content) like a Window root.
                        self.window_size = Some((r.width, r.height));
                        let (target_w, target_h) = self.main_outer_size(r.width, r.height);
                        if !self.main_on_screen {
                            gtk_window_set_default_size(self.main_window, target_w, target_h);
                        } else if self.main_content_size != Some((r.width, r.height)) {
                            let ww = gtk_widget_get_allocated_width(self.main_window);
                            let wh = gtk_widget_get_allocated_height(self.main_window);
                            if ww != target_w || wh != target_h {
                                gtk_window_resize(self.main_window, target_w, target_h);
                            }
                        }
                    }
                    if widgets::splitter::consume_geometry(self, id, r) {
                        if r.width <= 0 || r.height <= 0 {
                            self.collapsed.insert(id, true);
                            gtk_widget_hide(widget);
                            let parent = gtk_widget_get_parent(widget);
                            if !parent.is_null() {
                                gtk_widget_queue_draw(parent);
                            }
                        } else {
                            self.collapsed.remove(&id);
                            if self.visible_flags.get(&id).copied().unwrap_or(true) {
                                gtk_widget_show(widget);
                            }
                        }
                    } else {
                        let parent = gtk_widget_get_parent(widget);
                        if !parent.is_null() {
                            rsf_fixed_place(parent, widget, r.x, r.y, r.width, r.height);
                        }
                        // A collapsed 0x0 allocation (hidden tab page, false `rs-if=`
                        // subtree) must also hide the native child: GTK3 custom
                        // controls warn and paint artifacts when allocated 0x0.
                        if r.width <= 0 || r.height <= 0 {
                            self.collapsed.insert(id, true);
                            gtk_widget_hide(widget);
                            let parent = gtk_widget_get_parent(widget);
                            if !parent.is_null() {
                                gtk_widget_queue_draw(parent);
                            }
                        } else {
                            self.collapsed.remove(&id);
                            if self.visible_flags.get(&id).copied().unwrap_or(true) {
                                gtk_widget_show(widget);
                            }
                            if self.pending_focus == Some(id) {
                                self.apply_pending_focus();
                            }
                        }
                    }
                }
            }
            (PropKind::MinimumSize, PropValue::Rect(r)) => {
                if widget_kind == WidgetKind::Window {
                    let is_main = self
                        .window_stack
                        .iter()
                        .find(|e| e.node == id)
                        .map_or(false, |e| e.is_main);
                    let (extra_w, extra_h) = if is_main {
                        self.main_min_extra(r.width, r.height)
                    } else {
                        (0, 0)
                    };
                    if let Some(entry) = self.window_stack.iter().find(|e| e.node == id) {
                        if !entry.window.is_null() && !entry.content.is_null() {
                            rsf_gtk_window_set_min_size_with_chrome(
                                entry.window,
                                entry.content,
                                extra_w,
                                extra_h,
                                r.width,
                                r.height,
                            );
                        }
                    }
                } else if self.is_rootless_main_root(id)
                    && !self.main_window.is_null()
                    && !self.main_content.is_null()
                {
                    let (extra_w, extra_h) = self.main_min_extra(r.width, r.height);
                    rsf_gtk_window_set_min_size_with_chrome(
                        self.main_window,
                        self.main_content,
                        extra_w,
                        extra_h,
                        r.width,
                        r.height,
                    );
                }
            }
            (PropKind::FgColor, PropValue::Color(c))
            | (PropKind::BgColor, PropValue::Color(c)) => {
                let pair = self.colors.entry(id).or_default();
                if kind == PropKind::FgColor {
                    pair.0 = c;
                } else {
                    pair.1 = c;
                }
                let (fg, bg) = *pair;
                self.apply_widget_colors(id, widget_kind, widget, fg, bg);
                match widget_kind {
                    WidgetKind::Table => {
                        widgets::table::refresh_colors(self, id);
                    }
                    WidgetKind::Tree => {
                        widgets::tree::refresh_colors(self, id);
                    }
                    _ => {}
                }
            }
            (PropKind::Focus, PropValue::Bool(focused)) => {
                if !matches!(
                    widget_kind,
                    WidgetKind::Window | WidgetKind::Container | WidgetKind::Spacer
                ) {
                    if focused {
                        let usable = gtk_widget_get_visible(widget) != 0
                            && gtk_widget_get_mapped(widget) != 0;
                        if usable {
                            let target = widgets::focus_target(self, id, widget);
                            gtk_widget_grab_focus(target);
                        } else {
                            self.pending_focus = Some(id);
                        }
                    } else if self.pending_focus == Some(id) {
                        self.pending_focus = None;
                    }
                }
            }
            (PropKind::Tooltip, PropValue::Text(text)) => {
                if text.is_empty() {
                    gtk_widget_set_tooltip_text(widget, std::ptr::null());
                } else {
                    let c = support::cstring(&text);
                    gtk_widget_set_tooltip_text(widget, c.as_ptr());
                }
            }
            (PropKind::Align, PropValue::Text(align)) => match widget_kind {
                WidgetKind::Text => {
                    if let Some(&label) = self.labels.get(&id) {
                        widgets::text::set_alignment(label, &align);
                    }
                }
                WidgetKind::Button | WidgetKind::Hyperlink => {
                    let (x, y) = widgets::text::alignment(&align);
                    gtk_button_set_alignment(widget, x, y);
                }
                _ => {}
            },
            (PropKind::Canvas, PropValue::Canvas(w, h, commands)) => {
                if widget_kind == WidgetKind::SelfDrawn {
                    self.canvases.insert(id, (w, h, commands));
                    gtk_widget_queue_draw(widget);
                }
            }
            // Remaining props belong to widgets implemented in later phases;
            // they are accepted silently so the backend never panics.
            _ => {}
        }
    }

    pub(super) unsafe fn paint_self_drawn(
        &self,
        id: EltId,
        cr: *mut cairo_t,
        _w: i32,
        _h: i32,
    ) -> bool {
        let Some((_cw, _ch, commands)) = self.canvases.get(&id) else {
            return false;
        };
        let theme = crate::theme::cached_shared();
        widgets::self_drawn::draw_canvas(cr, commands, theme.as_ref());
        true
    }

    pub(super) fn current_top_window(&self) -> *mut GtkWidget {
        self.window_stack
            .last()
            .map(|e| e.window)
            .filter(|w| !w.is_null())
            .unwrap_or(self.main_window)
    }

    fn widget_preferred_size(widget: *mut GtkWidget) -> (i32, i32) {
        if widget.is_null() {
            return (0, 0);
        }
        unsafe {
            if gtk_widget_get_visible(widget) == 0 {
                return (0, 0);
            }
            let mut min = GtkRequisition::default();
            let mut nat = GtkRequisition::default();
            gtk_widget_get_preferred_size(widget, &mut min, &mut nat);
            (
                nat.width.max(min.width).max(0),
                nat.height.max(min.height).max(0),
            )
        }
    }

    /// Requisition of the main window chrome (menu bar and toolbars),
    /// excluding the `RsfFixed` content container whose own preferred size is
    /// zero.
    fn main_chrome_metrics(&self) -> (i32, i32, i32, i32) {
        let (menu_w, menu_h) = Self::widget_preferred_size(self.menu_bar_slot);
        let (top_w, top_h) = Self::widget_preferred_size(self.top_area);
        let (bottom_w, bottom_h) = Self::widget_preferred_size(self.bottom_area);
        let (left_w, left_h) = Self::widget_preferred_size(self.left_area);
        let (right_w, right_h) = Self::widget_preferred_size(self.right_area);
        let side_w = (left_w + right_w).max(0);
        let side_h = left_h.max(right_h).max(0);
        let bars_w = menu_w.max(top_w).max(bottom_w).max(0);
        let bars_h = (menu_h + top_h + bottom_h).max(0);
        (side_w, side_h, bars_w, bars_h)
    }

    fn main_outer_size(&self, content_w: i32, content_h: i32) -> (i32, i32) {
        let (side_w, side_h, bars_w, bars_h) = self.main_chrome_metrics();
        let width = (content_w.max(0) + side_w).max(bars_w);
        let height = bars_h + content_h.max(0).max(side_h);
        (width, height)
    }

    /// Extra width/height to add to a declared content minimum so the window's
    /// geometry hint also covers the chrome requisition.
    fn main_min_extra(&self, min_w: i32, min_h: i32) -> (i32, i32) {
        let (side_w, side_h, bars_w, bars_h) = self.main_chrome_metrics();
        let min_w = min_w.max(0);
        let min_h = min_h.max(0);
        let outer_w = (min_w + side_w).max(bars_w);
        let outer_h = bars_h + min_h.max(side_h);
        ((outer_w - min_w).max(0), (outer_h - min_h).max(0))
    }

    pub(super) fn finish_modal_for_node(&mut self, node: EltId, accept: bool) {
        let window = if let Some(session) = self
            .modal_stack
            .iter_mut()
            .rev()
            .find(|session| session.node == node)
        {
            if session.result.is_none() {
                session.result = Some(accept);
            }
            session.window
        } else {
            return;
        };
        let still_exists = self
            .window_stack
            .iter()
            .any(|entry| entry.node == node && entry.window == window);
        if still_exists && !window.is_null() {
            unsafe {
                gtk_widget_hide(window);
            }
        }
    }

    fn destroy_widget(&mut self, id: EltId) {
        let kind = self.kinds.get(&id).copied();
        widgets::table::forget(self, id);
        widgets::tree::forget(self, id);
        self.widget_shortcuts.remove(&id);
        if kind == Some(WidgetKind::Window) {
            if let Some(pos) = self.window_stack.iter().position(|e| e.node == id) {
                let entry = self.window_stack.remove(pos);
                self.default_buttons.retain(|&w, _| w != entry.window as usize);
                self.window_shortcuts.remove(&(entry.window as usize));
                if let Some(session) = self
                    .modal_stack
                    .iter_mut()
                    .rev()
                    .find(|session| session.node == id)
                {
                    if session.result.is_none() {
                        session.result = Some(false);
                    }
                }
                unsafe {
                    gtk_widget_hide(entry.window);
                }
                if !entry.is_main {
                    self.zombie_windows.push((entry.window, id));
                }
            }
        } else if kind.is_some() {
            // A destroyed default button must not leave a dangling pointer in
            // the window's default-widget slot.
            let keys: Vec<usize> = self
                .default_buttons
                .iter()
                .filter(|(_, &button)| button == id)
                .map(|(&key, _)| key)
                .collect();
            for key in keys {
                self.default_buttons.remove(&key);
                let window = key as *mut GtkWidget;
                if !window.is_null() {
                    unsafe {
                        gtk_window_set_default(window, std::ptr::null_mut());
                    }
                }
            }
        }
        if kind == Some(WidgetKind::Splitter) && !widgets::splitter::is_pane(self, id) {
            // GTK destroys the pane hosts and all their descendants along with
            // the splitter box. Forget their raw pointers before that happens
            // so later Destroy updates do not touch freed widgets.
            let owned = widgets::splitter::owned_widgets(self, id);
            for child in owned {
                self.widgets.remove(&child);
            }
        }
        widgets::splitter::forget(self, id);
        if let Some(im) = self.im_contexts.remove(&id) {
            if !im.is_null() {
                unsafe {
                    gtk_im_context_set_client_window(im, std::ptr::null_mut());
                    g_object_unref(im as *mut std::ffi::c_void);
                }
            }
        }
        if let Some(widget) = self.widgets.remove(&id) {
            if kind != Some(WidgetKind::Window) && !widget.is_null() {
                unsafe {
                    let parent = gtk_widget_get_parent(widget);
                    gtk_widget_destroy(widget);
                    if !parent.is_null() {
                        gtk_widget_queue_resize(parent);
                        gtk_widget_queue_draw(parent);
                    }
                }
            }
        }
        if let Some(dummy) = self.radio_dummies.remove(&id) {
            if !dummy.is_null() {
                unsafe {
                    gtk_widget_destroy(dummy);
                }
            }
        }
        if self.pending_focus == Some(id) {
            self.pending_focus = None;
        }
        self.self_drawn_order.retain(|&x| x != id);
        self.kinds.remove(&id);
        self.widget_window.remove(&id);
        self.labels.remove(&id);
        self.texts.remove(&id);
        self.hrefs.remove(&id);
        self.colors.remove(&id);
        self.aligns.remove(&id);
        self.icon_sizes.remove(&id);
        self.icons.remove(&id);
        self.canvases.remove(&id);
        self.options.remove(&id);
        self.selections.remove(&id);
        self.sel_ranges.remove(&id);
        self.int_ranges.remove(&id);
        self.float_ranges.remove(&id);
        self.requested_int_values.remove(&id);
        self.requested_float_values.remove(&id);
        self.progress_values.remove(&id);
        self.decimals.remove(&id);
        self.tab_selected.remove(&id);
        self.placeholders.remove(&id);
        self.visible_flags.remove(&id);
        self.collapsed.remove(&id);
        self.text_areas.remove(&id);
        self.rich_text_areas.remove(&id);
        self.list_views.remove(&id);
        self.date_entries.remove(&id);
        self.date_calendars.remove(&id);
        self.date_popovers.remove(&id);
        self.time_values.remove(&id);
        self.scroll_bars.remove(&id);
        self.self_drawn_preedit.remove(&id);
        self.self_drawn_modifiers.remove(&id);
        self.self_drawn_pressed.remove(&id);
        self.default_buttons.retain(|_, &mut bid| bid != id);
    }

    fn clean_zombies(&mut self) {
        let mut index = 0;
        while index < self.zombie_windows.len() {
            let (window, node) = self.zombie_windows[index];
            let has_children = self.widget_window.values().any(|&owner| owner == node);
            if has_children {
                index += 1;
            } else {
                self.zombie_windows.remove(index);
                if !window.is_null() {
                    unsafe {
                        gtk_widget_destroy(window);
                    }
                }
            }
        }
    }

    /// Attach one idle wake source to the default GLib main context, coalesced
    /// by the `scheduled` atomic. Safe to call from any thread.
    fn schedule_wake_source(&self) {
        unsafe {
            callbacks::schedule_wake(&self.wake_state);
        }
    }

    /// Signal a cross-thread wake: mark a Tick pending for the active tree
    /// (or the main/default token) and make sure the GLib loop has a live idle
    /// source so a blocking `g_main_context_iteration` returns even if the
    /// context was unowned when wake ran.
    fn signal_wake(&self, mark_pending: bool) {
        if mark_pending {
            let key = crate::ports::active::active_tree_opt()
                .map_or(0, |tree| tree as usize);
            self.wake_state.mark_pending(key);
        }
        self.schedule_wake_source();
    }

    /// Fire one Tick for `key`, restoring the pending token if the dispatch
    /// unwinds (for example a panic from a controller callback). The pending
    /// flag must not be lost on unwind.
    fn fire_pending_tick(&mut self, key: usize) {
        let Some(root) = self.root_id else {
            self.wake_state.mark_pending(key);
            self.schedule_wake_source();
            return;
        };
        struct PendingTickGuard {
            state: Arc<WakeState>,
            key: usize,
            armed: bool,
        }
        impl Drop for PendingTickGuard {
            fn drop(&mut self) {
                if self.armed {
                    self.state.mark_pending(self.key);
                    unsafe {
                        callbacks::schedule_wake(&self.state);
                    }
                }
            }
        }
        let mut guard = PendingTickGuard {
            state: Arc::clone(&self.wake_state),
            key,
            armed: true,
        };
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.fire_event(root, Event::Tick);
        }));
        if result.is_ok() {
            guard.armed = false;
        }
        drop(guard);
        if let Err(payload) = result {
            std::panic::resume_unwind(payload);
        }
    }

    pub(super) fn pump_tick(&mut self) {
        // Only consume the active tree's pending token. A modal dialog's Tick
        // must leave the main view's pending wake intact, and vice versa.
        let Some(active) = self.active_tree_ready_for_tick() else {
            // Either the main tree is still inside show_window/oninit before
            // the event loop starts, or an outer callback still owns the
            // active view's controller state. Leave the token pending;
            // `finish_event_dispatch`/the run loop re-checks it later.
            return;
        };
        let key = active as usize;
        if !self.wake_state.take_pending_for(key) {
            return;
        }
        self.fire_pending_tick(key);
    }

    /// Pump a pending Tick even while the active tree's event dispatch is on
    /// the stack. Used only by nested loops that run after the controller
    /// callback has returned (context-menu tracking), where borrowing the
    /// active state cannot re-enter a live callback borrow.
    pub(super) fn pump_tick_live(&mut self) {
        let Some(active) = crate::ports::active::active_tree_opt() else {
            return;
        };
        if self.is_main_tree(active) && !self.event_loop_started {
            return;
        }
        let key = active as usize;
        if self.wake_state.take_pending_for(key) {
            self.fire_pending_tick(key);
        }
    }

    /// Pump pending GTK events and a coalesced Tick. Used by progress
    /// `set_value` and other nested loops that drive the UI while a modal
    /// dialog is open.
    pub(super) fn pump_nested_nonblocking(&mut self) {
        self.pump_tick();
        unsafe {
            let mut rounds = 0;
            while g_main_context_pending(std::ptr::null_mut()) != 0 && rounds < 4096 {
                g_main_context_iteration(std::ptr::null_mut(), 0);
                rounds += 1;
            }
        }
        self.pump_tick();
    }

    pub(super) unsafe fn take_snapshot(&mut self, path: &PathBuf) {
        let window = self
            .window_stack
            .last()
            .map(|e| e.window)
            .unwrap_or(self.main_window);
        let c_path = support::cstring(&path.to_string_lossy());
        let (mut w, mut h) = (0i32, 0i32);
        let ok = rsf_gtk_snapshot(window, c_path.as_ptr(), &mut w, &mut h);
        if ok == 1 {
            let len = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
            eprintln!(
                "rsfusion: snapshot {} ({} bytes, {} widgets, content {}x{})",
                path.display(),
                len,
                self.widgets.len(),
                w,
                h
            );
        } else {
            eprintln!("rsfusion: snapshot {} failed", path.display());
        }
    }
}

impl Default for Gtk3Backend {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Gtk3Backend {
    fn drop(&mut self) {
        self.dropping = true;
        self.wake_state.detach_and_remove_source();
        if let Some(source) = self.snapshot_source.take() {
            unsafe {
                g_source_remove(source);
            }
        }
        dialogs::close_all_progress();
        unsafe {
            for tray in self.trays.drain(..) {
                if !tray.icon.is_null() {
                    gtk_status_icon_set_visible(tray.icon, 0);
                    g_object_unref(tray.icon as *mut std::ffi::c_void);
                }
                if !tray.menu.is_null() {
                    gtk_widget_destroy(tray.menu);
                }
            }
            let dialogs: Vec<*mut GtkWidget> = self
                .window_stack
                .iter()
                .filter(|e| !e.is_main && !e.window.is_null())
                .map(|e| e.window)
                .rev()
                .collect();
            // Innermost (most recently opened) dialogs are destroyed first;
            // destroy-with-parent may already have removed a child dialog.
            let mut destroyed: Vec<*mut GtkWidget> = Vec::new();
            for window in dialogs {
                if !window.is_null() && !destroyed.contains(&window) {
                    gtk_widget_destroy(window);
                    destroyed.push(window);
                }
            }
            for (window, _) in self.zombie_windows.drain(..) {
                if !window.is_null() && window != self.main_window {
                    gtk_widget_destroy(window);
                }
            }
            if !self.main_window.is_null() {
                gtk_widget_destroy(self.main_window);
                self.main_window = std::ptr::null_mut();
            }
            for (_, dummy) in self.radio_dummies.drain() {
                if !dummy.is_null() {
                    gtk_widget_destroy(dummy);
                }
            }
            for (_, im) in self.im_contexts.drain() {
                if !im.is_null() {
                    gtk_im_context_set_client_window(im, std::ptr::null_mut());
                    g_object_unref(im as *mut std::ffi::c_void);
                }
            }
            if !self.window_icon.is_null() {
                support::unref_pixbuf(self.window_icon);
                self.window_icon = std::ptr::null_mut();
            }
        }
        self.main_content = std::ptr::null_mut();
        self.main_root = std::ptr::null_mut();
        self.menu_bar_slot = std::ptr::null_mut();
        self.top_area = std::ptr::null_mut();
        self.middle_area = std::ptr::null_mut();
        self.left_area = std::ptr::null_mut();
        self.right_area = std::ptr::null_mut();
        self.bottom_area = std::ptr::null_mut();
        self.main_menu_bar = std::ptr::null_mut();
        self.main_accel_group = std::ptr::null_mut();
        self.widget_shortcuts.clear();
        self.window_shortcuts.clear();
        self.default_buttons.clear();
        self.widgets.clear();
        self.kinds.clear();
        self.window_stack.clear();
        self.text_areas.clear();
        self.rich_text_areas.clear();
        self.list_views.clear();
        self.date_entries.clear();
        self.date_calendars.clear();
        self.date_popovers.clear();
        self.splitter.states.clear();
        self.splitter.pane_parent.clear();
        self.tables.clear();
        self.trees.clear();
        self.table_cells.clear();
        self.modal_stack.clear();
    }
}

impl Services for Gtk3Backend {
    fn push_updates(&mut self, updates: Vec<InboundUpdate>) {
        for update in updates {
            match update {
                InboundUpdate::Create { id, parent, kind } => {
                    if self.root_id.is_none() {
                        self.root_id = Some(id);
                    }
                    unsafe {
                        self.create_widget(id, parent, kind);
                    }
                }
                InboundUpdate::Destroy { id } => {
                    self.destroy_widget(id);
                }
                InboundUpdate::SetProp {
                    id,
                    prop: (kind, value),
                } => {
                    unsafe {
                        self.apply_prop(id, kind, value);
                    }
                }
                InboundUpdate::SetCell {
                    table,
                    child,
                    row,
                    column,
                } => {
                    if self.tables.contains_key(&table) {
                        unsafe {
                            widgets::table::set_cell(self, table, child, row, column);
                        }
                    }
                }
                InboundUpdate::SetShortcuts { id, shortcuts } => {
                    self.store_widget_shortcuts(id, shortcuts);
                }
            }
        }
        self.clean_zombies();
    }

    fn pull_updates(&mut self) -> Vec<OutboundUpdate> {
        std::mem::take(&mut self.pending_outbound)
    }

    fn process_events(&mut self) {
        unsafe {
            while g_main_context_pending(std::ptr::null_mut()) != 0 {
                g_main_context_iteration(std::ptr::null_mut(), 0);
            }
        }
        self.pump_tick();
    }

    fn query(&self, id: EltId, what: QueryKind) -> (i32, i32) {
        let kind = self.kinds.get(&id).copied();
        let text = self.texts.get(&id).cloned().unwrap_or_default();
        if let (Some(kind), Some(&widget)) = (kind, self.widgets.get(&id)) {
            if !widget.is_null() {
                if let Some(size) = unsafe { support::native_hint(widget, kind, what) } {
                    return size;
                }
            }
        }
        support::fallback_query(kind, &text, what)
    }

    fn msgbox(&mut self, kind: MsgBoxKind, title: &str, msg: &str) {
        dialogs::msgbox(self, kind, title, msg);
    }

    fn confirm(&mut self, title: &str, msg: &str) -> bool {
        dialogs::confirm(self, title, msg)
    }

    fn open_file_dialog(&mut self, title: &str, filter: &str) -> Option<PathBuf> {
        dialogs::open_file_dialog(self, title, filter)
    }

    fn save_file_dialog(&mut self, title: &str, filter: &str) -> Option<PathBuf> {
        dialogs::save_file_dialog(self, title, filter)
    }

    fn pick_directory_dialog(&mut self, title: &str) -> Option<PathBuf> {
        dialogs::pick_directory_dialog(self, title)
    }

    fn set_clipboard_text(&mut self, text: &str) {
        dialogs::set_clipboard_text(text);
    }

    fn get_clipboard_text(&mut self) -> Option<String> {
        dialogs::get_clipboard_text(self)
    }

    fn show_context_menu(&mut self, items: &[MenuItem]) -> Option<usize> {
        dialogs::show_context_menu(self, items)
    }

    fn color_dialog(&mut self, initial: crate::types::Color) -> Option<crate::types::Color> {
        dialogs::color_dialog(self, initial)
    }

    fn font_dialog(&mut self, initial: crate::types::Font) -> Option<crate::types::Font> {
        dialogs::font_dialog(self, initial)
    }

    fn input_text(
        &mut self,
        title: &str,
        label: &str,
        initial: &str,
        password: bool,
    ) -> Option<String> {
        dialogs::input_text(self, title, label, initial, password)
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
        dialogs::input_int(self, title, label, initial, min, max, step)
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
        dialogs::input_double(self, title, label, initial, min, max, decimals)
    }

    fn input_item(
        &mut self,
        title: &str,
        label: &str,
        items: &[String],
        current: usize,
        editable: bool,
    ) -> Option<usize> {
        dialogs::input_item(self, title, label, items, current, editable)
    }

    fn progress_dialog_open(
        &mut self,
        title: &str,
        label: &str,
        min: i64,
        max: i64,
        cancelable: bool,
    ) -> u64 {
        dialogs::progress_dialog_open(self, title, label, min, max, cancelable)
    }

    fn progress_dialog_set_value(&mut self, id: u64, value: i64, label: &str) {
        dialogs::progress_dialog_set_value(self, id, value, label)
    }

    fn progress_dialog_cancelled(&self, id: u64) -> bool {
        dialogs::progress_dialog_cancelled(id)
    }

    fn progress_dialog_close(&mut self, id: u64) -> bool {
        dialogs::progress_dialog_close(id)
    }

    fn window_handle(&self) -> WindowHandle {
        WindowHandle(self.main_window as usize)
    }

    fn style_name(&self) -> String {
        support::style_name()
    }

    fn natural_button_size(
        &self,
        text: Option<&str>,
        icon: Option<&str>,
        icon_size: i32,
        flat: bool,
    ) -> (i32, i32) {
        support::natural_button_size(text, icon, icon_size, flat)
    }

    fn theme(&self) -> crate::theme::Theme {
        support::theme_now()
    }

    fn theme_refresher(&self) -> Option<fn() -> crate::theme::Theme> {
        Some(support::theme_now)
    }

    fn text_metrics_resolver(&self) -> Option<crate::canvas::TextMetricsResolver> {
        Some((support::measure_text, support::font_metrics))
    }

    fn measure_text(&self, font: &crate::canvas::FontSpec, text: &str) -> (i32, i32) {
        support::measure_text(font, text)
    }

    fn font_metrics(&self, font: &crate::canvas::FontSpec) -> crate::canvas::FontMetrics {
        support::font_metrics(font)
    }

    fn content_size(&self) -> Option<(i32, i32)> {
        if let Some(entry) = self.window_stack.last() {
            if !entry.on_screen || entry.content.is_null() {
                return None;
            }
            unsafe {
                let mapped = gtk_widget_get_mapped(entry.content) != 0;
                let (w, h) = entry.last_size.unwrap_or_else(|| {
                    (
                        gtk_widget_get_allocated_width(entry.content),
                        gtk_widget_get_allocated_height(entry.content),
                    )
                });
                if mapped && w > 0 && h > 0 {
                    Some((w, h))
                } else {
                    None
                }
            }
        } else if self.main_on_screen
            && !self.main_content.is_null()
            && !self.main_window.is_null()
        {
            unsafe {
                if gtk_widget_get_mapped(self.main_content) != 0 {
                    let (w, h) = self.main_content_size.unwrap_or_else(|| {
                        (
                            gtk_widget_get_allocated_width(self.main_content),
                            gtk_widget_get_allocated_height(self.main_content),
                        )
                    });
                    if w > 0 && h > 0 {
                        return Some((w, h));
                    }
                }
            }
            None
        } else {
            None
        }
    }

    fn wake(&self) {
        self.signal_wake(true);
    }

    fn waker(&self) -> crate::mpsc::Waker {
        let state = Arc::clone(&self.wake_state);
        // Capture the tree the view belongs to at registration time. The main
        // runner registers its waker just before `set_active`, so key 0 is
        // resolved to the main tree once `show_window` records it; a dialog
        // registers while its own tree is active and gets that tree's token.
        let tree_key = crate::ports::active::active_tree_opt().map_or(0, |tree| tree as usize);
        crate::mpsc::Waker::new(move || {
            if state.dead.load(Ordering::SeqCst) {
                return;
            }
            state.mark_pending(tree_key);
            unsafe {
                callbacks::schedule_wake(&state);
            }
        })
    }

    fn exec_modal(&mut self, id: EltId) -> bool {
        if self.snapshot_path.is_some() {
            eprintln!("rsfusion: snapshot: exec_modal skipped");
            return false;
        }
        let Some(pos) = self.window_stack.iter().position(|e| e.node == id) else {
            return false;
        };
        let (window, is_main) = {
            let entry = &mut self.window_stack[pos];
            entry.on_screen = true;
            (entry.window, entry.is_main)
        };
        if is_main || window.is_null() {
            return false;
        }
        self.modal_stack.push(ModalSession {
            node: id,
            window,
            result: None,
        });
        self.apply_pending_focus();
        unsafe {
            gtk_widget_show(window);
            while g_main_context_pending(std::ptr::null_mut()) != 0 {
                g_main_context_iteration(std::ptr::null_mut(), 0);
            }
        }
        // Keep the content area at the declared geometry even when a window
        // manager's client-side decoration reduces the client area on map.
        // Iterate a couple of times because GTK recomputes the CSD chrome
        // allowance after the first resize.
        let desired = self
            .window_stack
            .iter()
            .find(|e| e.node == id)
            .and_then(|e| e.desired_content_size);
        if let Some((want_w, want_h)) = desired {
            let content = self
                .window_stack
                .iter()
                .find(|e| e.node == id)
                .map(|e| e.content)
                .unwrap_or(std::ptr::null_mut());
            if !content.is_null() && !window.is_null() {
                for _ in 0..4 {
                    unsafe {
                        while g_main_context_pending(std::ptr::null_mut()) != 0 {
                            g_main_context_iteration(std::ptr::null_mut(), 0);
                        }
                    }
                    let cw = unsafe { gtk_widget_get_allocated_width(content) };
                    let ch = unsafe { gtk_widget_get_allocated_height(content) };
                    if cw == want_w && ch == want_h {
                        break;
                    }
                    unsafe {
                        // Compare content allocation and pass content dimensions
                        // directly: GTK accounts for CSD shadow/titlebar in
                        // gtk_window_resize, including the window/content delta
                        // here would double-count it.
                        gtk_window_resize(window, want_w, want_h);
                        while g_main_context_pending(std::ptr::null_mut()) != 0 {
                            g_main_context_iteration(std::ptr::null_mut(), 0);
                        }
                    }
                }
            }
        }
        self.apply_initial_focus();
        while !self.quitting {
            let done = self
                .modal_stack
                .iter()
                .rev()
                .find(|session| session.node == id)
                .map_or(true, |session| session.result.is_some());
            if done {
                break;
            }
            // Pump before blocking so a wake posted just before the loop is
            // never missed; the idle source guarantees the blocking iteration
            // returns for wakes posted after it.
            self.pump_tick();
            let done = self
                .modal_stack
                .iter()
                .rev()
                .find(|session| session.node == id)
                .map_or(true, |session| session.result.is_some());
            if done || self.quitting {
                break;
            }
            unsafe {
                g_main_context_iteration(std::ptr::null_mut(), 1);
            }
            self.pump_tick();
        }
        let result = if let Some(index) = self.modal_stack.iter().rposition(|s| s.node == id) {
            self.modal_stack.remove(index).result.unwrap_or(false)
        } else {
            false
        };
        let still_exists = self
            .window_stack
            .iter()
            .any(|entry| entry.node == id && entry.window == window);
        unsafe {
            if still_exists && !window.is_null() {
                gtk_widget_hide(window);
            }
        }
        // The dialog tree is about to be destroyed by the caller; drop any
        // undrained wake token belonging to it so stale keys cannot linger.
        if let Some(active) = crate::ports::active::active_tree_opt() {
            if !self.is_main_tree(active) {
                self.wake_state.remove_pending(active as usize);
            }
        }
        result
    }

    fn end_modal(&mut self, accept: bool) {
        if let Some(session) = self.modal_stack.last() {
            let node = session.node;
            self.finish_modal_for_node(node, accept);
        }
    }

    fn install_shortcuts(&mut self, root: EltId, shortcuts: &[crate::shortcut::Shortcut]) {
        self.install_window_shortcuts(root, shortcuts);
    }

    fn install_menu_bar(&mut self, root: EltId, entries: &[crate::menu::MenuBarEntry]) {
        unsafe {
            chrome::install_menu_bar(self, root, entries);
        }
    }

    fn install_tool_bar(&mut self, root: EltId, config: &crate::toolbar::ToolBarConfig) {
        unsafe {
            chrome::install_tool_bar(self, root, config);
        }
    }

    fn install_tray_icon(&mut self, root: EltId, config: &crate::tray::TrayIconConfig) {
        unsafe {
            chrome::install_tray_icon(self, root, config);
        }
    }

    fn quit(&mut self) {
        self.quitting = true;
        // Wake a sleeping event loop without manufacturing a Tick event.
        self.signal_wake(false);
    }
}

impl Gtk3Backend {
    fn store_widget_shortcuts(&mut self, id: EltId, shortcuts: Vec<crate::shortcut::Shortcut>) {
        self.store_widget_shortcut_list(id, shortcuts);
    }
}

impl Backend for Gtk3Backend {
    fn set_event_handler<F>(&mut self, f: F)
    where
        F: FnMut(&mut Gtk3Backend, EltId, Event) + 'static,
    {
        self.event_handler = Some(Box::new(f));
    }

    fn unmask_event(&mut self, _id: EltId, _kind: EventKind) {}

    fn set_window_icon(&mut self, name: &str) {
        unsafe {
            let pixbuf = support::pixbuf_for_icon(name);
            if pixbuf.is_null() {
                return;
            }
            if !self.main_window.is_null() {
                gtk_window_set_icon(self.main_window, pixbuf);
                gtk_window_set_default_icon(pixbuf);
            }
            if !self.window_icon.is_null() {
                support::unref_pixbuf(self.window_icon);
            }
            self.window_icon = pixbuf;
            for tray in &self.trays {
                if tray.uses_fallback && !tray.icon.is_null() {
                    let scaled = rsf_pixbuf_scale_square(pixbuf, 24);
                    if !scaled.is_null() {
                        gtk_status_icon_set_from_pixbuf(tray.icon, scaled);
                        support::unref_pixbuf(scaled);
                    }
                }
            }
        }
    }

    fn show_window(&mut self) {
        if self.main_window.is_null() {
            return;
        }
        // Record the main tree before any GLib iteration below can run an idle
        // wake callback; wakes queued from here through `oninit` stay pending
        // until `run_event_loop` starts.
        self.record_main_tree();
        unsafe {
            self.ensure_main_signals();
            if let Some((w, h)) = self.window_size {
                let (target_w, target_h) = self.main_outer_size(w, h);
                gtk_window_set_default_size(self.main_window, target_w, target_h);
            }
            gtk_widget_show(self.main_window);
            while g_main_context_pending(std::ptr::null_mut()) != 0 {
                g_main_context_iteration(std::ptr::null_mut(), 0);
            }
        }
        self.main_on_screen = true;
        if let Some(entry) = self.window_stack.iter_mut().find(|e| e.is_main) {
            entry.on_screen = true;
        }
        self.apply_initial_focus();
    }

    fn run_event_loop(&mut self) {
        if self.main_window.is_null() {
            return;
        }
        self.record_main_tree();
        self.event_loop_started = true;
        if let Some(path) = self.snapshot_path.clone() {
            let source = unsafe {
                callbacks::schedule_snapshot_timer(
                    self as *mut Gtk3Backend,
                    path,
                    self.snapshot_delay_ms,
                )
            };
            self.snapshot_source = Some(source);
        }
        while !self.quitting {
            if self.main_window.is_null() || self.dropping {
                break;
            }
            unsafe {
                if gtk_widget_get_visible(self.main_window) == 0 {
                    break;
                }
            }
            // Close the pump-then-block race: drain a pending wake before
            // blocking; wakes arriving after this attach an idle source and
            // make the blocking iteration return promptly.
            self.pump_tick();
            if self.quitting {
                break;
            }
            unsafe {
                if !self.main_window.is_null() {
                    g_main_context_iteration(std::ptr::null_mut(), 1);
                }
            }
            self.pump_tick();
        }
        if let Some(source) = self.snapshot_source.take() {
            unsafe {
                g_source_remove(source);
            }
        }
    }
}


#[cfg(test)]
mod wake_state_tests {
    use super::WakeState;

    #[test]
    fn pending_tokens_are_per_tree_and_main_key_migrates() {
        let state = WakeState::new();
        state.mark_pending(0);
        state.set_main_tree(42);
        assert!(state.has_pending_for(42));
        assert!(!state.has_pending_for(7));
        // Another tree cannot steal the main tree's pending token.
        assert!(!state.take_pending_for(7));
        assert!(state.has_pending_for(42));
        assert!(state.take_pending_for(42));
        state.mark_pending(7);
        assert!(!state.take_pending_for(42));
        assert!(state.has_pending_for(7));
        assert!(state.take_pending_for(7));
    }
}
