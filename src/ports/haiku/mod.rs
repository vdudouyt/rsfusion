//! Haiku native backend for rsfusion.
//!
//! `BApplication` is created on the main thread, but `BApplication::Run()` is
//! never called. Each `BWindow` owns its own looper thread (started by `Show()`)
//! and every native window/view/control hook only pushes a small event record
//! into the shim's mutex-protected queue. The Rust main thread runs a custom
//! pump: it drains that queue, pumps manually-posted application messages,
//! dispatches rsfusion callbacks with `fire_event`, and blocks on the queue's
//! condition variable between events. Modal dialogs drive the same pump in a
//! nested loop, so `active::with_active`'s thread-local view/tree always runs on
//! the main thread.
//!
//! All unsafe code stays under `src/ports/haiku/**`; the C++ shim exposes a raw
//! C ABI so no mangled libbe symbols leak into the Rust side.

mod chrome;
mod dialogs;
mod ffi;
mod support;

use crate::input::{InputEvent, InputModifiers, KeyEvent, MouseButton};
use crate::menu::MenuItem;
use crate::ports::{Backend, MsgBoxKind, Services};
use crate::shortcut::{Key, Shortcut};
use crate::tree::{EltId, Event, EventKind, InboundUpdate, OutboundUpdate, WidgetKind};
use crate::types::*;
use ffi::*;
use std::collections::{HashMap, HashSet, VecDeque};
use std::os::raw::c_char;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const SPLITTER_THICKNESS: i32 = 6;
const SPLITTER_MIN_PANE: i32 = 8;

struct WindowEntry {
    node: EltId,
    handle: u64,
    is_main: bool,
    on_screen: bool,
    last_size: Option<(i32, i32)>,
    desired_content_size: Option<(i32, i32)>,
}

struct ModalSession {
    node: EltId,
    handle: u64,
    result: Option<bool>,
}

struct ScrollBarState {
    horizontal: bool,
    page_step: i64,
}

#[derive(Clone, Copy)]
struct TableFlags {
    header: bool,
    show_grid: bool,
    word_wrap: bool,
    no_selection: bool,
    scrollbar: bool,
    row_height: i32,
}

impl Default for TableFlags {
    fn default() -> Self {
        Self {
            header: true,
            show_grid: true,
            word_wrap: true,
            no_selection: false,
            scrollbar: true,
            row_height: 24,
        }
    }
}

#[derive(Clone, Default)]
struct SplitterState {
    horizontal: bool,
    splitter_rect: Option<Rect>,
    panes: Vec<EltId>,
    positioned: bool,
    weights: HashMap<EltId, f64>,
    hidden: HashSet<EltId>,
    divider_positions: Vec<i32>,
}

#[derive(Clone)]
struct SplitterDrag {
    splitter: EltId,
    divider: usize,
    start_coord: f64,
    left_pane: EltId,
    right_pane: EltId,
    left_weight: f64,
    right_weight: f64,
    horizontal: bool,
}

#[derive(Default)]
struct SplitterSupport {
    states: HashMap<EltId, SplitterState>,
    pane_parent: HashMap<EltId, EltId>,
    pane_of: HashMap<EltId, EltId>,
    rel_rects: HashMap<EltId, Rect>,
    pane_core_rects: HashMap<EltId, Rect>,
    pane_rects: HashMap<EltId, Rect>,
    logical_parent: HashMap<EltId, EltId>,
    drag: Option<SplitterDrag>,
}

/// Cross-thread wake state, modelled on the GTK3 port's per-tree pending tokens.
/// Worker-thread wakers only mark a tree token and poke the C++ queue; they never
/// touch the backend or Haiku API from another thread.
struct WakeState {
    pending: Mutex<HashSet<usize>>,
    main_tree: AtomicUsize,
    dead: AtomicBool,
}

impl WakeState {
    fn new() -> Self {
        Self {
            pending: Mutex::new(HashSet::new()),
            main_tree: AtomicUsize::new(0),
            dead: AtomicBool::new(false),
        }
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

    /// Mark `key` pending. Returns true only when the token transitioned from
    /// absent to present (and the state is still alive), so bursts of worker
    /// wakes only post one native wake event.
    fn mark_pending(&self, key: usize) -> bool {
        if self.dead.load(Ordering::SeqCst) {
            return false;
        }
        let key = self.canonical_key(key);
        if let Ok(mut pending) = self.pending.lock() {
            return pending.insert(key);
        }
        false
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

    fn detach(&self) {
        self.dead.store(true, Ordering::SeqCst);
        self.clear_pending();
        self.main_tree.store(0, Ordering::SeqCst);
    }
}

pub struct HaikuBackend {
    main_window: u64,
    root_id: Option<EltId>,
    main_tree: Option<*mut crate::tree::WidgetTree>,
    event_loop_started: bool,
    wake_state: Arc<WakeState>,
    window_stack: Vec<WindowEntry>,
    modal_stack: Vec<ModalSession>,
    kinds: HashMap<EltId, WidgetKind>,
    id_to_key: HashMap<EltId, u64>,
    key_to_id: HashMap<u64, EltId>,
    tree_windows: HashMap<u32, u64>,
    tree_tags: HashMap<usize, u32>,
    next_node_key: u64,
    texts: HashMap<EltId, String>,
    placeholders: HashMap<EltId, String>,
    hrefs: HashMap<EltId, String>,
    icons: HashMap<EltId, String>,
    leading_icons: HashMap<EltId, String>,
    icon_sizes: HashMap<EltId, i32>,
    options: HashMap<EltId, Vec<String>>,
    selections: HashMap<EltId, Vec<usize>>,
    sel_ranges: HashMap<EltId, SelRange>,
    visible: HashMap<EltId, bool>,
    collapsed: HashMap<EltId, bool>,
    colors: HashMap<EltId, (Color, Color)>,
    aligns: HashMap<EltId, String>,
    int_ranges: HashMap<EltId, (i64, i64)>,
    float_ranges: HashMap<EltId, (f64, f64)>,
    requested_int_values: HashMap<EltId, i64>,
    requested_float_values: HashMap<EltId, f64>,
    progress_values: HashMap<EltId, i64>,
    decimals: HashMap<EltId, i32>,
    tab_selected: HashMap<EltId, i64>,
    time_values: HashMap<EltId, (u8, u8, u8)>,
    scroll_bars: HashMap<EltId, ScrollBarState>,
    table_cells: HashMap<EltId, (EltId, usize, usize)>,
    table_flags: HashMap<EltId, TableFlags>,
    grid_row_counts: HashMap<EltId, usize>,
    registered_icons: HashSet<String>,
    splitter: SplitterSupport,
    pending_focus: Option<EltId>,
    suppress_echo: bool,
    widget_shortcuts: HashMap<EltId, Vec<Shortcut>>,
    window_shortcuts: HashMap<u64, Vec<(EltId, Vec<Shortcut>)>>,
    default_buttons: HashMap<u64, EltId>,
    event_handler: Option<Box<dyn FnMut(&mut HaikuBackend, EltId, Event)>>,
    dispatch_trees: Vec<Option<*mut crate::tree::WidgetTree>>,
    pending_outbound: Vec<OutboundUpdate>,
    synthetic_events: VecDeque<(EltId, Event)>,
    deferred_events: VecDeque<(EltId, Event)>,
    quitting: bool,
    dropping: bool,
    snapshot_path: Option<PathBuf>,
    snapshot_delay_ms: u32,
    snapshot_started: Option<std::time::Instant>,
    snapshot_done: bool,
    service_done: HashMap<u64, bool>,
    progress_windows: HashMap<u64, u64>,
    next_progress_id: u64,
}

fn widget_kind_code(kind: WidgetKind) -> i32 {
    match kind {
        WidgetKind::Window => 0,
        WidgetKind::Container => 1,
        WidgetKind::Button => 2,
        WidgetKind::Text => 3,
        WidgetKind::TextField => 4,
        WidgetKind::TextArea => 5,
        WidgetKind::Table => 6,
        WidgetKind::ComboBox => 7,
        WidgetKind::CheckBox => 8,
        WidgetKind::ProgressBar => 9,
        WidgetKind::TabBar => 10,
        WidgetKind::Image => 11,
        WidgetKind::Slider => 12,
        WidgetKind::RadioButton => 13,
        WidgetKind::SpinBox => 14,
        WidgetKind::Hyperlink => 15,
        WidgetKind::DatePicker => 16,
        WidgetKind::ListBox => 17,
        WidgetKind::GroupBox => 18,
        WidgetKind::HLine => 19,
        WidgetKind::VLine => 20,
        WidgetKind::Spacer => 21,
        WidgetKind::SelfDrawn => 22,
        WidgetKind::Splitter => 23,
        WidgetKind::Tree => 24,
        WidgetKind::RichTextArea => 25,
        WidgetKind::DoubleSpinBox => 26,
        WidgetKind::ScrollBar => 27,
        WidgetKind::TimePicker => 28,
    }
}

fn as_i64(value: &PropValue) -> Option<i64> {
    match value {
        PropValue::Int(v) => Some(*v),
        PropValue::Float(v) if v.is_finite() => Some(v.round() as i64),
        _ => None,
    }
}

fn as_f64(value: &PropValue) -> Option<f64> {
    match value {
        PropValue::Float(v) if v.is_finite() => Some(*v),
        PropValue::Int(v) => Some(*v as f64),
        _ => None,
    }
}

fn strict_time_text(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 8 && bytes[2] == b':' && bytes[5] == b':'
}

fn tree_root_row_count(rows: &[Vec<String>]) -> usize {
    let mut stack_depth = 0usize;
    let mut roots = 0usize;
    for row in rows {
        let requested = row
            .first()
            .and_then(|cell| cell.trim().parse::<i64>().ok())
            .filter(|&value| value >= 0)
            .map(|value| value.min(100_000) as usize)
            .unwrap_or(0);
        let depth = requested.min(stack_depth);
        if depth == 0 {
            roots += 1;
        }
        stack_depth = depth + 1;
    }
    roots
}

fn is_focusable_kind(kind: WidgetKind) -> bool {
    matches!(
        kind,
        WidgetKind::Button
            | WidgetKind::CheckBox
            | WidgetKind::RadioButton
            | WidgetKind::TextField
            | WidgetKind::TextArea
            | WidgetKind::RichTextArea
            | WidgetKind::ComboBox
            | WidgetKind::ListBox
            | WidgetKind::Slider
            | WidgetKind::SpinBox
            | WidgetKind::DoubleSpinBox
            | WidgetKind::DatePicker
            | WidgetKind::TimePicker
            | WidgetKind::Table
            | WidgetKind::Tree
            | WidgetKind::TabBar
            | WidgetKind::ScrollBar
            | WidgetKind::SelfDrawn
    )
}

impl HaikuBackend {
    pub fn new() -> Self {
        unsafe {
            ffi::rsf_haiku_init();
            ffi::rsf_haiku_clear_events();
        }
        let main_window = unsafe { ffi::rsf_haiku_create_main_window() };
        Self {
            main_window,
            root_id: None,
            main_tree: None,
            event_loop_started: false,
            wake_state: Arc::new(WakeState::new()),
            window_stack: Vec::new(),
            modal_stack: Vec::new(),
            kinds: HashMap::new(),
            id_to_key: HashMap::new(),
            key_to_id: HashMap::new(),
            tree_windows: HashMap::new(),
            tree_tags: HashMap::new(),
            next_node_key: 1,
            texts: HashMap::new(),
            placeholders: HashMap::new(),
            hrefs: HashMap::new(),
            icons: HashMap::new(),
            leading_icons: HashMap::new(),
            icon_sizes: HashMap::new(),
            options: HashMap::new(),
            selections: HashMap::new(),
            sel_ranges: HashMap::new(),
            visible: HashMap::new(),
            collapsed: HashMap::new(),
            colors: HashMap::new(),
            aligns: HashMap::new(),
            int_ranges: HashMap::new(),
            float_ranges: HashMap::new(),
            requested_int_values: HashMap::new(),
            requested_float_values: HashMap::new(),
            progress_values: HashMap::new(),
            decimals: HashMap::new(),
            tab_selected: HashMap::new(),
            time_values: HashMap::new(),
            scroll_bars: HashMap::new(),
            table_cells: HashMap::new(),
            table_flags: HashMap::new(),
            grid_row_counts: HashMap::new(),
            registered_icons: HashSet::new(),
            splitter: SplitterSupport::default(),
            pending_focus: None,
            suppress_echo: false,
            widget_shortcuts: HashMap::new(),
            window_shortcuts: HashMap::new(),
            default_buttons: HashMap::new(),
            event_handler: None,
            dispatch_trees: Vec::new(),
            pending_outbound: Vec::new(),
            synthetic_events: VecDeque::new(),
            deferred_events: VecDeque::new(),
            quitting: false,
            dropping: false,
            snapshot_path: support::snapshot_path(),
            snapshot_delay_ms: support::snapshot_delay_ms(),
            snapshot_started: None,
            snapshot_done: false,
            service_done: HashMap::new(),
            progress_windows: HashMap::new(),
            next_progress_id: 1,
        }
    }

    fn record_main_tree(&mut self) {
        if self.main_tree.is_none() {
            if let Some(tree) = crate::ports::active::active_tree_opt() {
                self.main_tree = Some(tree);
                self.wake_state.set_main_tree(tree as usize);
                if let Some(root) = self.root_id {
                    self.tree_tags.insert(tree as usize, root.tree());
                }
            }
        }
    }

    fn is_main_tree(&self, tree: *mut crate::tree::WidgetTree) -> bool {
        match self.main_tree {
            Some(main) => main == tree,
            None => true,
        }
    }

    fn active_tree_tag(&self) -> Option<u32> {
        let active = crate::ports::active::active_tree_opt()?;
        let ptr = active as usize;
        if let Some(tag) = self.tree_tags.get(&ptr) {
            return Some(*tag);
        }
        if self.main_tree.map(|tree| tree as usize) == Some(ptr) {
            if let Some(root) = self.root_id {
                return Some(root.tree());
            }
        }
        self.modal_stack.last().map(|session| session.node.tree())
    }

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

    pub fn fire_event(&mut self, id: EltId, event: Event) {
        let Some(handler) = self.event_handler.as_mut() else {
            return;
        };
        let handler: *mut Box<dyn FnMut(&mut HaikuBackend, EltId, Event)> = handler;
        let active_tree = crate::ports::active::active_tree_opt();
        self.dispatch_trees.push(active_tree);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
            (*handler)(self, id, event);
        }));
        self.dispatch_trees.pop();
        if let Err(payload) = result {
            std::panic::resume_unwind(payload);
        }
    }

    fn active_tree_is_dispatching(&self) -> Option<u32> {
        let active = crate::ports::active::active_tree_opt()?;
        if self
            .dispatch_trees
            .iter()
            .any(|entry| *entry == Some(active))
        {
            self.tree_tags
                .get(&(active as usize))
                .copied()
                .or_else(|| self.root_id.map(|root| root.tree()))
        } else {
            None
        }
    }

    fn queue_or_fire_event(&mut self, id: EltId, event: Event) {
        let exists = self.kinds.contains_key(&id)
            || self.window_stack.iter().any(|entry| entry.node == id);
        if !exists {
            return;
        }
        let active_tag = self.active_tree_tag();
        if active_tag.map_or(false, |tag| tag != id.tree())
            || self.active_tree_is_dispatching().is_some()
        {
            // Nested modal/progress loops must not re-enter the controller
            // state that is currently borrowed by the outer callback. Native
            // dialog completion/quit state is handled directly; callbacks are
            // drained once that callback returns.
            self.deferred_events.push_back((id, event));
            return;
        }
        self.fire_event(id, event);
    }

    fn drain_deferred_events(&mut self) {
        if self.deferred_events.is_empty() {
            return;
        }
        let active_tag = self.active_tree_tag();
        let dispatching = self.active_tree_is_dispatching().is_some();
        let pending = std::mem::take(&mut self.deferred_events);
        for (id, event) in pending {
            let exists = self.kinds.contains_key(&id)
                || self.window_stack.iter().any(|entry| entry.node == id);
            if !exists {
                continue;
            }
            if dispatching || active_tag.map_or(false, |tag| tag != id.tree()) {
                self.deferred_events.push_back((id, event));
            } else {
                self.fire_event(id, event);
            }
        }
    }

    fn fire_pending_tick(&mut self, key: usize) {
        let Some(root) = self.root_id else {
            if self.wake_state.mark_pending(key) {
                unsafe {
                    ffi::rsf_haiku_post_wake();
                }
            }
            return;
        };
        struct PendingTickGuard {
            state: Arc<WakeState>,
            key: usize,
            armed: bool,
        }
        impl Drop for PendingTickGuard {
            fn drop(&mut self) {
                if self.armed && self.state.mark_pending(self.key) {
                    unsafe {
                        ffi::rsf_haiku_post_wake();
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

    fn pump_tick(&mut self) {
        let Some(active) = self.active_tree_ready_for_tick() else {
            return;
        };
        let key = active as usize;
        if !self.wake_state.take_pending_for(key) {
            return;
        }
        self.fire_pending_tick(key);
    }

    /// Pump a pending Tick even while the active tree's event dispatch is on
    /// the stack. Used by the context-menu tracking loop after the controller
    /// callback has returned.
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

    /// Pump native queued events and a deferred Tick during a progress loop.
    pub(super) fn pump_nested_nonblocking(&mut self) {
        self.pump_app_messages();
        self.pump_synthetic_events();
        self.pump_pending_native(256);
        self.drain_deferred_events();
        self.pump_tick();
    }

    fn read_widget_text(&self, id: EltId) -> String {
        let Some(&key) = self.id_to_key.get(&id) else {
            return String::new();
        };
        let len = unsafe { ffi::rsf_haiku_get_text(key, std::ptr::null_mut(), 0) };
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u8; len as usize + 1];
        unsafe {
            ffi::rsf_haiku_get_text(key, buf.as_mut_ptr() as *mut c_char, buf.len() as i32);
        }
        let nul = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        String::from_utf8_lossy(&buf[..nul]).into_owned()
    }

    fn read_rich_html(&self, id: EltId) -> String {
        let Some(&key) = self.id_to_key.get(&id) else {
            return String::new();
        };
        let len = unsafe { ffi::rsf_haiku_get_rich_html(key, std::ptr::null_mut(), 0) };
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u8; len as usize + 1];
        unsafe {
            ffi::rsf_haiku_get_rich_html(key, buf.as_mut_ptr() as *mut c_char, buf.len() as i32);
        }
        let nul = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        String::from_utf8_lossy(&buf[..nul]).into_owned()
    }

    fn effective_visible(&self, id: EltId) -> bool {
        if !self.visible.get(&id).copied().unwrap_or(true)
            || self.collapsed.get(&id).copied().unwrap_or(false)
        {
            return false;
        }
        let mut current = self.splitter.logical_parent.get(&id).copied();
        let mut guard = 0usize;
        while let Some(parent) = current {
            if !self.visible.get(&parent).copied().unwrap_or(true)
                || self.collapsed.get(&parent).copied().unwrap_or(false)
            {
                return false;
            }
            current = self.splitter.logical_parent.get(&parent).copied();
            guard += 1;
            if guard > 100_000 {
                break;
            }
        }
        true
    }

    /// Flat native views are siblings under the window content view, so hiding
    /// or collapsing a container/splitter must propagate to its logical
    /// descendants. Table cell widgets are skipped because they live inside the
    /// clipped table cell host and are managed by the table view itself.
    fn sync_subtree_visibility(&mut self, root: EltId) {
        let mut all = vec![root];
        all.extend(self.logical_descendants(root));
        for node in all {
            if self.table_cells.contains_key(&node) {
                continue;
            }
            let Some(&key) = self.id_to_key.get(&node) else {
                continue;
            };
            if self.kinds.get(&node) == Some(&WidgetKind::Window) {
                continue;
            }
            let visible = self.effective_visible(node);
            unsafe {
                ffi::rsf_haiku_set_visible(key, if visible { 1 } else { 0 });
            }
            if visible && self.pending_focus == Some(node) {
                self.try_apply_pending_focus();
            }
        }
    }

    fn apply_text(&mut self, id: EltId, kind: WidgetKind, text: String) {
        let Some(&key) = self.id_to_key.get(&id) else {
            return;
        };
        match kind {
            WidgetKind::DatePicker => {
                let Some(date) = support::parse_date(&text) else {
                    return;
                };
                let iso = support::format_date(date);
                if self.texts.get(&id) == Some(&iso) {
                    return;
                }
                self.texts.insert(id, iso.clone());
                let c = support::cstring(&iso);
                let previous = self.suppress_echo;
                self.suppress_echo = true;
                unsafe {
                    ffi::rsf_haiku_set_text(key, c.as_ptr());
                }
                self.suppress_echo = previous;
            }
            WidgetKind::TimePicker => {
                let Some(time) = support::parse_time(&text) else {
                    return;
                };
                let formatted = support::format_time(time);
                if self.texts.get(&id) == Some(&formatted) {
                    return;
                }
                self.time_values.insert(id, time);
                self.texts.insert(id, formatted.clone());
                let c = support::cstring(&formatted);
                let previous = self.suppress_echo;
                self.suppress_echo = true;
                unsafe {
                    ffi::rsf_haiku_set_text(key, c.as_ptr());
                }
                self.suppress_echo = previous;
            }
            WidgetKind::RichTextArea => {
                if self.texts.get(&id) == Some(&text) {
                    return;
                }
                self.texts.insert(id, text.clone());
                let parsed = support::parse_rich_html(&text);
                let clean_text = String::from_utf8_lossy(&parsed.text).into_owned();
                let c = support::cstring(&clean_text);
                let clean_href = String::from_utf8_lossy(&parsed.href_buf).into_owned();
                let href_c = support::cstring(&clean_href);
                let previous = self.suppress_echo;
                self.suppress_echo = true;
                unsafe {
                    ffi::rsf_haiku_set_rich_html(
                        key,
                        c.as_ptr(),
                        c.as_bytes().len() as i32,
                        parsed.runs.as_ptr(),
                        parsed.runs.len() as i32,
                        href_c.as_ptr(),
                        href_c.as_bytes().len() as i32,
                    );
                }
                self.suppress_echo = previous;
            }
            WidgetKind::ComboBox => {
                self.texts.insert(id, text.clone());
                let previous = self.suppress_echo;
                self.suppress_echo = true;
                let c = support::cstring(&text);
                unsafe {
                    ffi::rsf_haiku_set_text(key, c.as_ptr());
                }
                self.suppress_echo = previous;
            }
            WidgetKind::Image => {
                if self.texts.get(&id) == Some(&text) {
                    return;
                }
                self.texts.insert(id, text.clone());
                let c = support::cstring(&text);
                unsafe {
                    ffi::rsf_haiku_set_text(key, c.as_ptr());
                }
                self.apply_image_source(id, &text);
            }
            _ => {
                if self.texts.get(&id) == Some(&text) {
                    return;
                }
                self.texts.insert(id, text.clone());
                let previous = self.suppress_echo;
                self.suppress_echo = true;
                let c = support::cstring(&text);
                unsafe {
                    ffi::rsf_haiku_set_text(key, c.as_ptr());
                }
                if kind == WidgetKind::TextField {
                    self.apply_sel_range(id);
                }
                self.suppress_echo = previous;
            }
        }
    }

    fn apply_image_source(&mut self, id: EltId, name: &str) {
        let Some(&key) = self.id_to_key.get(&id) else {
            return;
        };
        let bytes = crate::icon::icon_bytes(name);
        unsafe {
            match bytes {
                Some(data) if !data.is_empty() => {
                    ffi::rsf_haiku_set_image(key, data.as_ptr(), data.len() as i32);
                }
                _ => ffi::rsf_haiku_set_image(key, std::ptr::null(), 0),
            }
        }
    }

    fn apply_widget_icon(&mut self, id: EltId) {
        let Some(&key) = self.id_to_key.get(&id) else {
            return;
        };
        let size = self.icon_sizes.get(&id).copied().unwrap_or(16).max(1);
        let name = self.icons.get(&id).cloned().unwrap_or_default();
        let bytes = if name.is_empty() {
            None
        } else {
            crate::icon::icon_bytes(&name)
        };
        unsafe {
            match bytes {
                Some(data) if !data.is_empty() => {
                    ffi::rsf_haiku_set_widget_icon(
                        key,
                        data.as_ptr(),
                        data.len() as i32,
                        size,
                    );
                }
                _ => ffi::rsf_haiku_set_widget_icon(key, std::ptr::null(), 0, size),
            }
        }
    }

    fn apply_leading_icon(&mut self, id: EltId) {
        let Some(&key) = self.id_to_key.get(&id) else {
            return;
        };
        let name = self.leading_icons.get(&id).cloned().unwrap_or_default();
        let bytes = if name.is_empty() {
            None
        } else {
            crate::icon::icon_bytes(&name)
        };
        unsafe {
            match bytes {
                Some(data) if !data.is_empty() => {
                    ffi::rsf_haiku_set_leading_icon(key, data.as_ptr(), data.len() as i32);
                }
                _ => ffi::rsf_haiku_set_leading_icon(key, std::ptr::null(), 0),
            }
        }
    }

    fn apply_sel_range(&mut self, id: EltId) {
        let Some(&key) = self.id_to_key.get(&id) else {
            return;
        };
        let range = self.sel_ranges.get(&id).copied().unwrap_or(SelRange::None);
        let text = self.texts.get(&id).cloned().unwrap_or_default();
        let (start, end) = support::char_range_to_bytes(&text, range);
        unsafe {
            ffi::rsf_haiku_set_sel_range(key, start, end);
        }
    }

    fn apply_options(&mut self, id: EltId) {
        let Some(&key) = self.id_to_key.get(&id) else {
            return;
        };
        let options = self.options.get(&id).cloned().unwrap_or_default();
        let (text_buf, spans) = support::encode_spans(&options);
        let c_text = String::from_utf8_lossy(&text_buf).into_owned();
        let c = support::cstring(&c_text);
        unsafe {
            ffi::rsf_haiku_set_options(
                key,
                c.as_ptr(),
                c.as_bytes().len() as i32,
                spans.as_ptr(),
                options.len() as i32,
            );
        }
        if self.kinds.get(&id) == Some(&WidgetKind::ListBox) {
            if let Some(rows) = self.selections.get(&id).cloned() {
                let irows: Vec<i32> = rows.iter().map(|&r| r as i32).collect();
                unsafe {
                    ffi::rsf_haiku_set_selection(key, irows.as_ptr(), irows.len() as i32);
                }
            }
        }
    }

    fn apply_tabs(&mut self, id: EltId) {
        let Some(&key) = self.id_to_key.get(&id) else {
            return;
        };
        let tabs = self.options.get(&id).cloned().unwrap_or_default();
        let (text_buf, spans) = support::encode_spans(&tabs);
        let c_text = String::from_utf8_lossy(&text_buf).into_owned();
        let c = support::cstring(&c_text);
        unsafe {
            ffi::rsf_haiku_set_tabs(
                key,
                c.as_ptr(),
                c.as_bytes().len() as i32,
                spans.as_ptr(),
                tabs.len() as i32,
            );
        }
        self.apply_selected_index(id);
    }

    fn apply_selected_index(&mut self, id: EltId) {
        let Some(&key) = self.id_to_key.get(&id) else {
            return;
        };
        let count = self.options.get(&id).map(|v| v.len()).unwrap_or(0);
        let requested = self.tab_selected.get(&id).copied().unwrap_or(0);
        let index = if count > 0 {
            requested.clamp(0, count as i64 - 1)
        } else {
            0
        };
        self.tab_selected.insert(id, index);
        unsafe {
            ffi::rsf_haiku_set_selected_index(key, index as i32);
        }
    }

    fn apply_columns(&mut self, id: EltId, rows: &[Vec<String>], is_rows: bool) {
        let Some(&key) = self.id_to_key.get(&id) else {
            return;
        };
        let (text, cells, row_lens) = support::serialize_grid_rows(rows);
        unsafe {
            ffi::rsf_haiku_set_columns(
                key,
                text.as_ptr() as *const c_char,
                text.len() as i32,
                cells.as_ptr(),
                (cells.len() / 2) as i32,
                row_lens.as_ptr(),
                row_lens.len() as i32,
                if is_rows { 1 } else { 0 },
            );
        }
    }

    fn register_markup_icons(&mut self, rows: &[Vec<String>]) {
        for name in support::markup_icon_names(rows) {
            if self.registered_icons.contains(&name) {
                continue;
            }
            if let Some(bytes) = crate::icon::icon_bytes(&name) {
                if !bytes.is_empty() {
                    let c = support::cstring(&name);
                    unsafe {
                        ffi::rsf_haiku_register_icon(
                            c.as_ptr(),
                            bytes.as_ptr(),
                            bytes.len() as i32,
                        );
                    }
                }
            }
            self.registered_icons.insert(name);
        }
    }

    fn apply_rows(&mut self, id: EltId, rows: &[Vec<String>]) {
        let Some(&key) = self.id_to_key.get(&id) else {
            return;
        };
        self.register_markup_icons(rows);
        let (text, cells, row_lens) = support::serialize_grid_rows(rows);
        unsafe {
            ffi::rsf_haiku_set_rows(
                key,
                text.as_ptr() as *const c_char,
                text.len() as i32,
                cells.as_ptr(),
                (cells.len() / 2) as i32,
                row_lens.as_ptr(),
                row_lens.len() as i32,
            );
        }
        let row_count = match self.kinds.get(&id).copied() {
            Some(WidgetKind::Tree) => tree_root_row_count(rows),
            _ => rows.len(),
        };
        self.grid_row_counts.insert(id, row_count);
        self.reapply_grid_selection(id, row_count);
    }

    fn reapply_grid_selection(&mut self, id: EltId, row_count: usize) {
        let no_selection = self
            .table_flags
            .get(&id)
            .map_or(false, |f| f.no_selection);
        if no_selection {
            self.selections.insert(id, Vec::new());
            if let Some(&key) = self.id_to_key.get(&id) {
                let previous = self.suppress_echo;
                self.suppress_echo = true;
                unsafe {
                    ffi::rsf_haiku_set_selection(key, std::ptr::null(), 0);
                }
                self.suppress_echo = previous;
            }
            return;
        }
        let stored = self.selections.get(&id).cloned().unwrap_or_default();
        let mut valid: Vec<usize> = stored
            .into_iter()
            .filter(|&row| row < row_count)
            .collect();
        valid.sort_unstable();
        valid.dedup();
        self.selections.insert(id, valid.clone());
        if let Some(&key) = self.id_to_key.get(&id) {
            let irows: Vec<i32> = valid.iter().map(|&row| row as i32).collect();
            let previous = self.suppress_echo;
            self.suppress_echo = true;
            unsafe {
                ffi::rsf_haiku_set_selection(
                    key,
                    if irows.is_empty() {
                        std::ptr::null()
                    } else {
                        irows.as_ptr()
                    },
                    irows.len() as i32,
                );
            }
            self.suppress_echo = previous;
        }
    }

    fn send_table_flags(&mut self, id: EltId) {
        let Some(&key) = self.id_to_key.get(&id) else {
            return;
        };
        let flags = self.table_flags.get(&id).copied().unwrap_or_default();
        unsafe {
            ffi::rsf_haiku_set_table_flags(
                key,
                if flags.header { 1 } else { 0 },
                if flags.show_grid { 1 } else { 0 },
                if flags.word_wrap { 1 } else { 0 },
                if flags.no_selection { 1 } else { 0 },
                if flags.scrollbar { 1 } else { 0 },
                flags.row_height,
            );
        }
    }

    fn read_grid_selection(&self, id: EltId) -> Vec<usize> {
        let Some(&key) = self.id_to_key.get(&id) else {
            return Vec::new();
        };
        let count = unsafe { ffi::rsf_haiku_get_selection(key, std::ptr::null_mut(), 0) };
        if count <= 0 {
            return Vec::new();
        }
        let mut rows = vec![0i32; count as usize];
        let got = unsafe {
            ffi::rsf_haiku_get_selection(key, rows.as_mut_ptr(), rows.len() as i32)
        };
        rows.truncate(got.max(0) as usize);
        rows.into_iter()
            .filter(|&r| r >= 0)
            .map(|r| r as usize)
            .collect()
    }

    fn apply_colors(&mut self, id: EltId) {
        let Some(&key) = self.id_to_key.get(&id) else {
            return;
        };
        let (fg, bg) = self
            .colors
            .get(&id)
            .copied()
            .unwrap_or((Color::Inherit, Color::Inherit));
        let fg_rgb = support::color_rgb(fg);
        let bg_rgb = support::color_rgb(bg);
        let (fr, fg_g, fb) = fg_rgb.unwrap_or((0, 0, 0));
        let (br, bg_g, bb) = bg_rgb.unwrap_or((0, 0, 0));
        unsafe {
            ffi::rsf_haiku_set_colors(
                key,
                if fg_rgb.is_some() { 1 } else { 0 },
                fr as i32,
                fg_g as i32,
                fb as i32,
                if bg_rgb.is_some() { 1 } else { 0 },
                br as i32,
                bg_g as i32,
                bb as i32,
            );
        }
    }

    fn sync_int_display(&mut self, id: EltId) {
        let Some(&key) = self.id_to_key.get(&id) else {
            return;
        };
        let kind = self.kinds.get(&id).copied();
        let default_range = if kind == Some(WidgetKind::ProgressBar) {
            (0, 100)
        } else {
            (0, 99)
        };
        let (lo, hi) = self.int_ranges.get(&id).copied().unwrap_or(default_range);
        let raw = if kind == Some(WidgetKind::ProgressBar) {
            self.progress_values.get(&id).copied().unwrap_or(lo)
        } else {
            self.requested_int_values.get(&id).copied().unwrap_or(lo)
        };
        let clamped = raw.clamp(lo.min(hi), lo.max(hi));
        unsafe {
            match kind {
                Some(WidgetKind::Slider) | Some(WidgetKind::SpinBox) => {
                    ffi::rsf_haiku_set_int_range(key, lo.min(hi) as i32, lo.max(hi) as i32);
                    ffi::rsf_haiku_set_int_value(key, clamped as i32);
                }
                Some(WidgetKind::ScrollBar) => {
                    ffi::rsf_haiku_set_int_range(key, lo.min(hi) as i32, lo.max(hi) as i32);
                    if let Some(state) = self.scroll_bars.get(&id) {
                        ffi::rsf_haiku_set_page_step(key, state.page_step as i32);
                        ffi::rsf_haiku_set_orientation(
                            key,
                            if state.horizontal { 1 } else { 0 },
                        );
                    }
                    ffi::rsf_haiku_set_int_value(key, clamped as i32);
                }
                Some(WidgetKind::ProgressBar) => {
                    ffi::rsf_haiku_set_int_range(key, lo.min(hi) as i32, lo.max(hi) as i32);
                    let value = raw.clamp(lo.min(hi), lo.max(hi));
                    self.progress_values.insert(id, value);
                    ffi::rsf_haiku_set_progress(key, value as i32);
                }
                _ => {}
            }
        }
    }

    fn sync_float_display(&mut self, id: EltId) {
        let Some(&key) = self.id_to_key.get(&id) else {
            return;
        };
        if self.kinds.get(&id) != Some(&WidgetKind::DoubleSpinBox) {
            return;
        }
        let (lo, hi) = self.float_ranges.get(&id).copied().unwrap_or((0.0, 99.99));
        let raw = self
            .requested_float_values
            .get(&id)
            .copied()
            .unwrap_or(lo);
        let clamped = raw.clamp(lo.min(hi), lo.max(hi));
        let decimals = self.decimals.get(&id).copied().unwrap_or(2);
        unsafe {
            ffi::rsf_haiku_set_float_range(key, lo.min(hi), lo.max(hi));
            ffi::rsf_haiku_set_decimals(key, decimals);
            ffi::rsf_haiku_set_float_value(key, clamped);
        }
    }

    fn create_node(&mut self, id: EltId, parent: Option<EltId>, kind: WidgetKind) {
        if self.root_id.is_none() {
            self.root_id = Some(id);
        }
        if let Some(tree) = crate::ports::active::active_tree_opt() {
            self.tree_tags.insert(tree as usize, id.tree());
        }
        if let Some(parent) = parent {
            self.splitter.logical_parent.insert(id, parent);
        }
        let key = self.next_node_key;
        self.next_node_key = self.next_node_key.saturating_add(1);
        self.id_to_key.insert(id, key);
        self.key_to_id.insert(key, id);
        self.kinds.insert(id, kind);
        self.visible.insert(id, true);
        if kind == WidgetKind::Splitter {
            self.splitter.states.insert(id, SplitterState::default());
        }
        if kind == WidgetKind::TimePicker {
            self.time_values.insert(id, (0, 0, 0));
        }
        if kind == WidgetKind::ProgressBar {
            self.int_ranges.insert(id, (0, 100));
            self.progress_values.insert(id, 0);
        }

        if kind == WidgetKind::Window {
            let is_main = self.root_id == Some(id);
            let handle = unsafe {
                if is_main {
                    ffi::rsf_haiku_bind_window_node(self.main_window, key);
                    self.main_window
                } else {
                    let handle = ffi::rsf_haiku_create_dialog_window();
                    let parent_handle = self
                        .window_stack
                        .last()
                        .map(|entry| entry.handle)
                        .unwrap_or(self.main_window);
                    ffi::rsf_haiku_bind_dialog_parent(handle, parent_handle);
                    ffi::rsf_haiku_bind_window_node(handle, key);
                    handle
                }
            };
            self.tree_windows.insert(id.tree(), handle);
            self.window_stack.push(WindowEntry {
                node: id,
                handle,
                is_main,
                on_screen: false,
                last_size: None,
                desired_content_size: None,
            });
            return;
        }

        let has_main_entry = self.window_stack.iter().any(|entry| entry.is_main);
        if !has_main_entry && self.root_id == Some(id) {
            unsafe {
                ffi::rsf_haiku_bind_window_node(self.main_window, key);
            }
            self.tree_windows.insert(id.tree(), self.main_window);
            self.window_stack.push(WindowEntry {
                node: id,
                handle: self.main_window,
                is_main: true,
                on_screen: false,
                last_size: None,
                desired_content_size: None,
            });
        }

        let window = self
            .tree_windows
            .get(&id.tree())
            .copied()
            .unwrap_or(self.main_window);
        let code = widget_kind_code(kind);
        unsafe {
            ffi::rsf_haiku_create_widget(key, window, code);
        }
        self.register_splitter_relation(id, parent);
        if let Some(&(table, row, column)) = self.table_cells.get(&id) {
            if let Some(&table_key) = self.id_to_key.get(&table) {
                unsafe {
                    ffi::rsf_haiku_set_cell(
                        table_key,
                        key,
                        row as i32,
                        column as i32,
                    );
                }
            }
        }
        let pending_for_table: Vec<(EltId, usize, usize)> = self
            .table_cells
            .iter()
            .filter_map(|(&child, &(table, row, column))| {
                (table == id).then_some((child, row, column))
            })
            .collect();
        for (child, row, column) in pending_for_table {
            if let Some(&child_key) = self.id_to_key.get(&child) {
                unsafe {
                    ffi::rsf_haiku_set_cell(
                        key,
                        child_key,
                        row as i32,
                        column as i32,
                    );
                }
            }
        }
    }

    fn register_splitter_relation(&mut self, id: EltId, parent: Option<EltId>) {
        let Some(parent) = parent else {
            return;
        };
        if self.kinds.get(&parent) == Some(&WidgetKind::Splitter) {
            // Direct child of a splitter: adopt it as a pane.
            let weight = {
                let Some(state) = self.splitter.states.get(&parent) else {
                    return;
                };
                if state.weights.is_empty() {
                    1.0
                } else {
                    let total: f64 = state.weights.values().sum();
                    (total / state.weights.len() as f64).max(1.0)
                }
            };
            if let Some(state) = self.splitter.states.get_mut(&parent) {
                if !state.panes.contains(&id) {
                    state.panes.push(id);
                }
                state.hidden.remove(&id);
                state.weights.insert(id, weight);
            }
            self.splitter.pane_parent.insert(id, parent);
            self.splitter.pane_of.insert(id, id);
            self.splitter.rel_rects.remove(&id);
            self.splitter.pane_core_rects.remove(&id);
            self.splitter.pane_rects.remove(&id);
            return;
        }
        if let Some(pane) = self.splitter.pane_of.get(&parent).copied() {
            self.splitter.pane_of.insert(id, pane);
            self.splitter.rel_rects.remove(&id);
        }
    }

    fn logical_descendants(&self, id: EltId) -> Vec<EltId> {
        let mut out = Vec::new();
        let mut stack = vec![id];
        while let Some(current) = stack.pop() {
            for (&child, &parent) in &self.splitter.logical_parent {
                if parent == current {
                    out.push(child);
                    stack.push(child);
                }
            }
        }
        out
    }

    fn cleanup_splitter_subtree(&mut self, root: EltId) {
        let descendants = self.logical_descendants(root);
        let mut all = descendants;
        all.push(root);
        for id in all {
            self.splitter.logical_parent.remove(&id);
            self.splitter.rel_rects.remove(&id);
            self.splitter.pane_core_rects.remove(&id);
            self.splitter.pane_rects.remove(&id);
            if let Some(splitter) = self.splitter.pane_parent.remove(&id) {
                if let Some(state) = self.splitter.states.get_mut(&splitter) {
                    state.panes.retain(|&pane| pane != id);
                    state.weights.remove(&id);
                    state.hidden.remove(&id);
                }
            }
            self.splitter.pane_of.remove(&id);
            self.splitter.states.remove(&id);
        }
    }

    fn forget_node_state(&mut self, id: EltId) {
        self.kinds.remove(&id);
        self.visible.remove(&id);
        self.collapsed.remove(&id);
        self.texts.remove(&id);
        self.placeholders.remove(&id);
        self.hrefs.remove(&id);
        self.icons.remove(&id);
        self.leading_icons.remove(&id);
        self.icon_sizes.remove(&id);
        self.options.remove(&id);
        self.selections.remove(&id);
        self.sel_ranges.remove(&id);
        self.colors.remove(&id);
        self.aligns.remove(&id);
        self.int_ranges.remove(&id);
        self.float_ranges.remove(&id);
        self.requested_int_values.remove(&id);
        self.requested_float_values.remove(&id);
        self.progress_values.remove(&id);
        self.decimals.remove(&id);
        self.tab_selected.remove(&id);
        self.time_values.remove(&id);
        self.scroll_bars.remove(&id);
        self.table_flags.remove(&id);
        self.grid_row_counts.remove(&id);
        self.table_cells
            .retain(|child, (table, _, _)| *child != id && *table != id);
        self.widget_shortcuts.remove(&id);
        self.default_buttons.retain(|_, button| *button != id);
        if self.pending_focus == Some(id) {
            self.pending_focus = None;
        }
    }

    fn destroy_node(&mut self, id: EltId) {
        if let Some(drag) = &self.splitter.drag {
            if drag.splitter == id || drag.left_pane == id || drag.right_pane == id {
                self.splitter.drag = None;
            }
        }
        let kind = self.kinds.get(&id).copied();
        if kind == Some(WidgetKind::Splitter) {
            let is_pane = self.splitter.pane_parent.contains_key(&id);
            if !is_pane {
                self.cleanup_splitter_subtree(id);
            }
        }
        if let Some(&parent_splitter) = self.splitter.pane_parent.get(&id) {
            self.splitter.pane_core_rects.remove(&id);
            self.splitter.pane_rects.remove(&id);
            self.cleanup_splitter_subtree(id);
            if self.splitter.states.contains_key(&parent_splitter) {
                self.apply_splitter_layout(parent_splitter);
            }
        } else if self.splitter.pane_of.contains_key(&id) {
            self.splitter.logical_parent.remove(&id);
            self.splitter.rel_rects.remove(&id);
            self.splitter.pane_of.remove(&id);
        } else {
            self.splitter.logical_parent.remove(&id);
        }

        let Some(key) = self.id_to_key.remove(&id) else {
            return;
        };
        self.key_to_id.remove(&key);
        self.forget_node_state(id);

        if kind == Some(WidgetKind::Window) {
            let Some(pos) = self.window_stack.iter().position(|entry| entry.node == id) else {
                return;
            };
            let entry = self.window_stack.remove(pos);
            let handle = entry.handle;
            let tree = id.tree();
            self.tree_windows.remove(&tree);
            self.window_shortcuts.remove(&handle);
            self.default_buttons.remove(&handle);
            if let Some(session) = self.modal_stack.iter_mut().find(|s| s.node == id) {
                if session.result.is_none() {
                    session.result = Some(false);
                }
            }
            let ids: Vec<EltId> = self
                .id_to_key
                .keys()
                .copied()
                .filter(|node| node.tree() == tree)
                .collect();
            for node in ids {
                if let Some(k) = self.id_to_key.remove(&node) {
                    self.key_to_id.remove(&k);
                }
                self.forget_node_state(node);
                self.splitter.pane_parent.remove(&node);
                self.splitter.pane_of.remove(&node);
                self.splitter.states.remove(&node);
                self.splitter.logical_parent.remove(&node);
                self.splitter.rel_rects.remove(&node);
                self.splitter.pane_core_rects.remove(&node);
                self.splitter.pane_rects.remove(&node);
            }
            self.tree_tags.retain(|_, &mut tag| tag != tree);
            if self.pending_focus.map_or(false, |focus| focus.tree() == tree) {
                self.pending_focus = None;
            }
            self.default_buttons.remove(&handle);
            unsafe {
                ffi::rsf_haiku_destroy_window(handle);
            }
        } else {
            unsafe {
                ffi::rsf_haiku_destroy_widget(key);
            }
        }
    }

    fn apply_window_geometry(&mut self, handle: u64, width: i32, height: i32) {
        if width <= 0 || height <= 0 {
            return;
        }
        let Some(idx) = self.window_stack.iter().position(|entry| entry.handle == handle) else {
            return;
        };
        let is_echo = self.window_stack[idx].on_screen
            && self.window_stack[idx].last_size == Some((width, height));
        if is_echo {
            return;
        }
        self.window_stack[idx].desired_content_size = Some((width, height));
        unsafe {
            ffi::rsf_haiku_resize_window(handle, width, height);
        }
        if self.window_stack[idx].on_screen {
            self.window_stack[idx].last_size = Some((width, height));
        }
    }

    fn apply_window_min_size(&mut self, handle: u64, min_width: i32, min_height: i32) {
        let (mut out_w, mut out_h) = (0i32, 0i32);
        unsafe {
            ffi::rsf_haiku_set_window_min_size(
                handle,
                min_width,
                min_height,
                &mut out_w,
                &mut out_h,
            );
        }
        if out_w <= 0 || out_h <= 0 {
            return;
        }
        let Some(idx) = self.window_stack.iter().position(|entry| entry.handle == handle) else {
            return;
        };
        if self.window_stack[idx].on_screen
            && self.window_stack[idx].last_size != Some((out_w, out_h))
        {
            self.window_stack[idx].last_size = Some((out_w, out_h));
            let node = self.window_stack[idx].node;
            self.synthetic_events.push_back((node, Event::Resized));
        }
    }

    fn apply_window_prop(&mut self, handle: u64, kind: PropKind, value: PropValue) {
        match (kind, value) {
            (PropKind::Title, PropValue::Text(title)) => {
                let c = support::cstring(&title);
                unsafe {
                    ffi::rsf_haiku_set_window_title(handle, c.as_ptr());
                }
            }
            (PropKind::Geometry, PropValue::Rect(rect)) => {
                self.apply_window_geometry(handle, rect.width, rect.height);
            }
            (PropKind::MinimumSize, PropValue::Rect(rect)) => {
                self.apply_window_min_size(handle, rect.width, rect.height);
            }
            _ => {}
        }
    }

    fn compute_splitter_panes(&self, splitter: EltId) -> Vec<(EltId, Rect, i32)> {
        let Some(state) = self.splitter.states.get(&splitter) else {
            return Vec::new();
        };
        let Some(rect) = state.splitter_rect else {
            return Vec::new();
        };
        let visible: Vec<EltId> = state
            .panes
            .iter()
            .copied()
            .filter(|pane| !state.hidden.contains(pane))
            .collect();
        if visible.is_empty() || rect.width <= 0 || rect.height <= 0 {
            return Vec::new();
        }
        let horizontal = state.horizontal;
        let axis = if horizontal { rect.width } else { rect.height };
        let cross = if horizontal { rect.height } else { rect.width };
        let gaps = if visible.len() > 1 {
            SPLITTER_THICKNESS * (visible.len() as i32 - 1)
        } else {
            0
        };
        let available = (axis - gaps).max(0);
        let total: f64 = visible
            .iter()
            .map(|pane| state.weights.get(pane).copied().unwrap_or(1.0).max(0.01))
            .sum();
        let total = if total <= 0.0 {
            visible.len() as f64
        } else {
            total
        };
        let mut result = Vec::with_capacity(visible.len());
        let mut used = 0i32;
        let mut cursor = 0i32;
        for (i, pane) in visible.iter().enumerate() {
            let size = if i + 1 == visible.len() {
                (available - used).max(0)
            } else {
                let w = state.weights.get(pane).copied().unwrap_or(1.0).max(0.01);
                ((w / total) * available as f64).round() as i32
            };
            used += size;
            let (lx, ly, lw, lh) = if horizontal {
                (cursor, 0, size, cross)
            } else {
                (0, cursor, cross, size)
            };
            let local = Rect {
                x: lx,
                y: ly,
                width: lw,
                height: lh,
            };
            result.push((*pane, local, size));
            cursor += size + SPLITTER_THICKNESS;
        }
        result
    }

    fn apply_splitter_layout(&mut self, splitter: EltId) {
        let Some(state) = self.splitter.states.get(&splitter).cloned() else {
            return;
        };
        let Some(rect) = state.splitter_rect else {
            return;
        };
        let panes = self.compute_splitter_panes(splitter);
        if panes.is_empty() {
            if let Some(&key) = self.id_to_key.get(&splitter) {
                unsafe {
                    ffi::rsf_haiku_splitter_set_layout(
                        key,
                        if state.horizontal { 1 } else { 0 },
                        std::ptr::null(),
                        0,
                    );
                }
            }
            return;
        }
        let horizontal = state.horizontal;
        let count = panes.len();
        let mut dividers: Vec<i32> = Vec::new();
        let mut native_rects: Vec<(EltId, Rect)> = Vec::new();
        for (i, (pane, local, size)) in panes.iter().enumerate() {
            let native = Rect {
                x: rect.x + local.x,
                y: rect.y + local.y,
                width: local.width,
                height: local.height,
            };
            if i + 1 < count {
                let d = if horizontal {
                    local.x + size + SPLITTER_THICKNESS / 2
                } else {
                    local.y + size + SPLITTER_THICKNESS / 2
                };
                dividers.push(d);
            }
            if let Some(st) = self.splitter.states.get_mut(&splitter) {
                st.divider_positions = dividers.clone();
            }
            self.splitter.pane_rects.insert(*pane, native);
            native_rects.push((*pane, native));
        }
        if let Some(&key) = self.id_to_key.get(&splitter) {
            unsafe {
                ffi::rsf_haiku_splitter_set_layout(
                    key,
                    if horizontal { 1 } else { 0 },
                    dividers.as_ptr(),
                    dividers.len() as i32,
                );
            }
        }
        for (pane, native) in native_rects {
            self.apply_native_geometry_to_subtree(pane, native, Some(splitter));
        }
    }

    fn apply_native_geometry_to_subtree(
        &mut self,
        id: EltId,
        rect: Rect,
        from_splitter: Option<EltId>,
    ) {
        if let Some(&key) = self.id_to_key.get(&id) {
            let visible = self.effective_visible(id);
            unsafe {
                ffi::rsf_haiku_set_geometry(key, rect.x, rect.y, rect.width, rect.height);
                ffi::rsf_haiku_set_visible(key, if visible { 1 } else { 0 });
            }
        }
        if self.kinds.get(&id) == Some(&WidgetKind::Splitter) {
            if let Some(state) = self.splitter.states.get_mut(&id) {
                state.splitter_rect = Some(rect);
            }
            self.apply_splitter_layout(id);
        }
        let Some(pane) = self.splitter.pane_of.get(&id).copied() else {
            return;
        };
        if pane != id {
            return;
        }
        // Re-flow descendants whose pane owner is this pane. (Descendants owned
        // by a nested splitter pane are placed by that nested splitter.)
        let (core_w, core_h) = self
            .splitter
            .pane_core_rects
            .get(&pane)
            .map(|r| (r.width.max(1), r.height.max(1)))
            .unwrap_or((rect.width.max(1), rect.height.max(1)));
        let sx = rect.width as f32 / core_w as f32;
        let sy = rect.height as f32 / core_h as f32;
        let descendants: Vec<EltId> = self
            .splitter
            .pane_of
            .iter()
            .filter(|(child, owner)| **owner == pane && **child != pane)
            .map(|(&child, _)| child)
            .collect();
        for child in descendants {
            let Some(rel) = self.splitter.rel_rects.get(&child).copied() else {
                continue;
            };
            let x = (rel.x as f32 * sx).round() as i32;
            let y = (rel.y as f32 * sy).round() as i32;
            let w = if rel.width > 0 {
                ((rel.width as f32 * sx).round() as i32).max(1)
            } else {
                0
            };
            let h = if rel.height > 0 {
                ((rel.height as f32 * sy).round() as i32).max(1)
            } else {
                0
            };
            let child_rect = Rect {
                x: rect.x + x,
                y: rect.y + y,
                width: w,
                height: h,
            };
            if let Some(&key) = self.id_to_key.get(&child) {
                let visible = self.effective_visible(child);
                unsafe {
                    ffi::rsf_haiku_set_geometry(
                        key,
                        child_rect.x,
                        child_rect.y,
                        child_rect.width,
                        child_rect.height,
                    );
                    ffi::rsf_haiku_set_visible(key, if visible { 1 } else { 0 });
                }
            }
            if self.kinds.get(&child) == Some(&WidgetKind::Splitter) {
                if let Some(state) = self.splitter.states.get_mut(&child) {
                    state.splitter_rect = Some(child_rect);
                }
                self.apply_splitter_layout(child);
            }
        }
        let _ = from_splitter;
    }

    fn consume_splitter_geometry(&mut self, id: EltId, rect: Rect) -> bool {
        if let Some(&splitter) = self.splitter.pane_parent.get(&id) {
            if !self.splitter.states.contains_key(&splitter) {
                return false;
            }
            if let Some(state) = self.splitter.states.get(&splitter) {
                if state.hidden.contains(&id) {
                    return true;
                }
            }
            self.splitter.pane_core_rects.insert(id, rect);
            let should_derive = {
                let Some(state) = self.splitter.states.get(&splitter) else {
                    return true;
                };
                if state.positioned {
                    false
                } else {
                    let visible: Vec<EltId> = state
                        .panes
                        .iter()
                        .copied()
                        .filter(|pane| !state.hidden.contains(pane))
                        .collect();
                    !visible.is_empty()
                        && visible
                            .iter()
                            .all(|pane| self.splitter.pane_core_rects.contains_key(pane))
                }
            };
            if should_derive {
                let horizontal = self
                    .splitter
                    .states
                    .get(&splitter)
                    .map(|s| s.horizontal)
                    .unwrap_or(false);
                let visible: Vec<EltId> = self
                    .splitter
                    .states
                    .get(&splitter)
                    .map(|s| {
                        s.panes
                            .iter()
                            .copied()
                            .filter(|pane| !s.hidden.contains(pane))
                            .collect()
                    })
                    .unwrap_or_default();
                if let Some(state) = self.splitter.states.get_mut(&splitter) {
                    state.positioned = true;
                    for pane in visible {
                        if let Some(core) = self.splitter.pane_core_rects.get(&pane).copied() {
                            let extent = if horizontal {
                                core.width
                            } else {
                                core.height
                            };
                            let weight = if extent > 0 { extent as f64 } else { 1.0 };
                            state.weights.insert(pane, weight);
                        }
                    }
                }
            }
            if self
                .splitter
                .states
                .get(&splitter)
                .map(|s| s.positioned)
                .unwrap_or(false)
            {
                self.apply_splitter_layout(splitter);
            }
            return true;
        }
        if let Some(pane) = self.splitter.pane_of.get(&id).copied() {
            if pane == id {
                return false;
            }
            let origin = self
                .splitter
                .pane_core_rects
                .get(&pane)
                .copied()
                .unwrap_or(Rect {
                    x: rect.x,
                    y: rect.y,
                    width: rect.width.max(1),
                    height: rect.height.max(1),
                });
            let rel = Rect {
                x: rect.x - origin.x,
                y: rect.y - origin.y,
                width: rect.width,
                height: rect.height,
            };
            self.splitter.rel_rects.insert(id, rel);
            let pane_rect = self.splitter.pane_rects.get(&pane).copied();
            if let Some(pane_rect) = pane_rect {
                let core_w = origin.width.max(1);
                let core_h = origin.height.max(1);
                let sx = pane_rect.width as f32 / core_w as f32;
                let sy = pane_rect.height as f32 / core_h as f32;
                let x = pane_rect.x + (rel.x as f32 * sx).round() as i32;
                let y = pane_rect.y + (rel.y as f32 * sy).round() as i32;
                let w = if rel.width > 0 {
                    ((rel.width as f32 * sx).round() as i32).max(1)
                } else {
                    0
                };
                let h = if rel.height > 0 {
                    ((rel.height as f32 * sy).round() as i32).max(1)
                } else {
                    0
                };
                let placed = Rect {
                    x,
                    y,
                    width: w,
                    height: h,
                };
                if let Some(&key) = self.id_to_key.get(&id) {
                    let visible = self.effective_visible(id);
                    unsafe {
                        ffi::rsf_haiku_set_geometry(key, x, y, w, h);
                        ffi::rsf_haiku_set_visible(key, if visible { 1 } else { 0 });
                    }
                }
                if self.kinds.get(&id) == Some(&WidgetKind::Splitter) {
                    if let Some(state) = self.splitter.states.get_mut(&id) {
                        state.splitter_rect = Some(placed);
                    }
                    self.apply_splitter_layout(id);
                }
                return true;
            }
            return true;
        }
        false
    }

    fn update_splitter_pane_visibility(&mut self, id: EltId, visible: bool) {
        let Some(&splitter) = self.splitter.pane_parent.get(&id) else {
            return;
        };
        if let Some(state) = self.splitter.states.get_mut(&splitter) {
            if visible {
                state.hidden.remove(&id);
                if !state.weights.contains_key(&id) {
                    let weight = if state.weights.is_empty() {
                        1.0
                    } else {
                        state.weights.values().sum::<f64>() / state.weights.len() as f64
                    };
                    state.weights.insert(id, weight.max(1.0));
                }
            } else {
                state.hidden.insert(id);
            }
        }
        if !visible {
            self.splitter.pane_rects.remove(&id);
        }
        self.apply_splitter_layout(splitter);
    }

    fn handle_splitter_mouse(&mut self, node: EltId, ev: &HaikuEvent) {
        let kind = ev.kind;
        if kind == RSF_EV_MOUSE_DOWN {
            let Some(state) = self.splitter.states.get(&node).cloned() else {
                return;
            };
            let Some(rect) = state.splitter_rect else {
                return;
            };
            let panes = self.compute_splitter_panes(node);
            if panes.len() < 2 {
                return;
            }
            let horizontal = state.horizontal;
            let coord = if horizontal { ev.x } else { ev.y } as f64;
            let cross = if horizontal { ev.y } else { ev.x };
            if cross < 0 || cross > if horizontal { rect.height } else { rect.width } {
                return;
            }
            let mut found = None;
            for i in 0..panes.len() - 1 {
                let (pane, local, size) = &panes[i];
                let gap_start = if horizontal {
                    (local.x + size) as f64
                } else {
                    (local.y + size) as f64
                };
                let gap_end = gap_start + SPLITTER_THICKNESS as f64;
                if coord >= gap_start - 2.0 && coord <= gap_end + 2.0 {
                    let left_weight = state.weights.get(pane).copied().unwrap_or(1.0);
                    let right_pane = panes[i + 1].0;
                    let right_weight = state.weights.get(&right_pane).copied().unwrap_or(1.0);
                    found = Some(SplitterDrag {
                        splitter: node,
                        divider: i,
                        start_coord: coord,
                        left_pane: *pane,
                        right_pane,
                        left_weight,
                        right_weight,
                        horizontal,
                    });
                    break;
                }
            }
            if found.is_some() {
                self.splitter.drag = found;
            }
        } else if kind == RSF_EV_MOUSE_MOVE {
            let drag = self.splitter.drag.clone();
            let Some(drag) = drag else { return };
            if drag.splitter != node {
                return;
            }
            let Some(state) = self.splitter.states.get(&node).cloned() else {
                return;
            };
            let Some(rect) = state.splitter_rect else {
                return;
            };
            let panes = self.compute_splitter_panes(node);
            let count = panes.len();
            if count < 2 {
                return;
            }
            let axis = if drag.horizontal { rect.width } else { rect.height };
            let gaps = SPLITTER_THICKNESS * (count as i32 - 1);
            let available = (axis - gaps).max(0);
            let total: f64 = state
                .panes
                .iter()
                .filter(|pane| !state.hidden.contains(*pane))
                .map(|pane| state.weights.get(pane).copied().unwrap_or(1.0).max(0.01))
                .sum();
            if available <= 0 || total <= 0.0 {
                return;
            }
            let coord = if drag.horizontal { ev.x } else { ev.y } as f64;
            let scale = total / available as f64;
            let delta = (coord - drag.start_coord) * scale;
            let pair = drag.left_weight + drag.right_weight;
            let mut min_weight = SPLITTER_MIN_PANE as f64 * scale;
            if min_weight * 2.0 > pair {
                min_weight = pair / 2.0;
            }
            let mut left = (drag.left_weight + delta).clamp(min_weight, pair - min_weight);
            if left < 0.01 {
                left = 0.01;
            }
            let mut right = pair - left;
            if right < 0.01 {
                right = 0.01;
            }
            if let Some(state) = self.splitter.states.get_mut(&node) {
                state.weights.insert(drag.left_pane, left);
                state.weights.insert(drag.right_pane, right);
            }
            self.apply_splitter_layout(node);
            let _ = drag.divider;
        } else if kind == RSF_EV_MOUSE_UP {
            if let Some(drag) = self.splitter.drag.clone() {
                if drag.splitter == node {
                    self.splitter.drag = None;
                }
            }
        }
    }

    fn apply_prop(&mut self, id: EltId, kind: PropKind, value: PropValue) {
        let widget_kind = self.kinds.get(&id).copied();
        if widget_kind == Some(WidgetKind::Window) {
            if let Some(handle) = self
                .window_stack
                .iter()
                .find(|entry| entry.node == id)
                .map(|entry| entry.handle)
            {
                self.apply_window_prop(handle, kind, value);
            }
            return;
        }

        let is_main_root = self.root_id == Some(id)
            && self
                .window_stack
                .iter()
                .any(|entry| entry.is_main && entry.node == id);
        if is_main_root {
            match kind {
                PropKind::Title | PropKind::Geometry | PropKind::MinimumSize => {
                    self.apply_window_prop(self.main_window, kind, value.clone());
                }
                _ => {}
            }
        }

        let Some(&key) = self.id_to_key.get(&id) else {
            return;
        };

        match (kind, value) {
            (PropKind::Text, PropValue::Text(text)) => {
                if let Some(k) = widget_kind {
                    self.apply_text(id, k, text);
                }
            }
            (PropKind::Title, PropValue::Text(title)) => {
                if widget_kind == Some(WidgetKind::GroupBox) {
                    self.texts.insert(id, title.clone());
                    let c = support::cstring(&title);
                    unsafe {
                        ffi::rsf_haiku_set_title(key, c.as_ptr());
                    }
                }
            }
            (PropKind::Href, PropValue::Text(href)) => {
                self.hrefs.insert(id, href.clone());
                let c = support::cstring(&href);
                unsafe {
                    ffi::rsf_haiku_set_href(key, c.as_ptr());
                }
            }
            (PropKind::Placeholder, PropValue::Text(text)) => {
                self.placeholders.insert(id, text.clone());
                let c = support::cstring(&text);
                unsafe {
                    ffi::rsf_haiku_set_placeholder(key, c.as_ptr());
                }
            }
            (PropKind::Password, PropValue::Bool(password)) => unsafe {
                ffi::rsf_haiku_set_password(key, if password { 1 } else { 0 });
            },
            (PropKind::SelRange, PropValue::SelRange(range)) => {
                self.sel_ranges.insert(id, range);
                self.apply_sel_range(id);
            }
            (PropKind::LeadingIcon, PropValue::Text(name)) => {
                if name.is_empty() {
                    self.leading_icons.remove(&id);
                } else {
                    self.leading_icons.insert(id, name);
                }
                self.apply_leading_icon(id);
            }
            (PropKind::Icon, PropValue::Text(name)) => {
                if name.is_empty() {
                    self.icons.remove(&id);
                } else {
                    self.icons.insert(id, name);
                }
                self.apply_widget_icon(id);
            }
            (PropKind::IconSize, PropValue::Int(size)) => {
                let size = size.clamp(0, i32::MAX as i64) as i32;
                self.icon_sizes.insert(id, if size > 0 { size } else { 16 });
                if self.icons.contains_key(&id) {
                    self.apply_widget_icon(id);
                }
            }
            (PropKind::Geometry, PropValue::Rect(rect)) => {
                if self.consume_splitter_geometry(id, rect) {
                    return;
                }
                if self.kinds.get(&id) == Some(&WidgetKind::Splitter) {
                    if let Some(state) = self.splitter.states.get_mut(&id) {
                        state.splitter_rect = Some(rect);
                    }
                }
                self.collapsed
                    .insert(id, rect.width <= 0 || rect.height <= 0);
                unsafe {
                    ffi::rsf_haiku_set_geometry(
                        key,
                        rect.x,
                        rect.y,
                        rect.width,
                        rect.height,
                    );
                }
                self.sync_subtree_visibility(id);
                if self.kinds.get(&id) == Some(&WidgetKind::Splitter)
                    && self
                        .splitter
                        .states
                        .get(&id)
                        .map(|s| s.positioned)
                        .unwrap_or(false)
                {
                    self.apply_splitter_layout(id);
                }
            }
            (PropKind::Visible, PropValue::Bool(visible)) => {
                self.visible.insert(id, visible);
                if self.splitter.pane_parent.contains_key(&id) {
                    self.update_splitter_pane_visibility(id, visible);
                }
                self.sync_subtree_visibility(id);
                if widget_kind == Some(WidgetKind::Splitter)
                    && visible
                    && self
                        .splitter
                        .states
                        .get(&id)
                        .and_then(|state| state.splitter_rect)
                        .is_some()
                {
                    self.apply_splitter_layout(id);
                }
            }
            (PropKind::Enabled, PropValue::Bool(enabled)) => unsafe {
                ffi::rsf_haiku_set_enabled(key, if enabled { 1 } else { 0 });
            },
            (PropKind::Checked, PropValue::Bool(checked)) => {
                let previous = self.suppress_echo;
                self.suppress_echo = true;
                unsafe {
                    ffi::rsf_haiku_set_checked(key, if checked { 1 } else { 0 });
                }
                self.suppress_echo = previous;
            }
            (PropKind::FgColor, PropValue::Color(color)) => {
                let pair = self.colors.entry(id).or_insert((Color::Inherit, Color::Inherit));
                pair.0 = color;
                self.apply_colors(id);
            }
            (PropKind::BgColor, PropValue::Color(color)) => {
                let pair = self.colors.entry(id).or_insert((Color::Inherit, Color::Inherit));
                pair.1 = color;
                self.apply_colors(id);
            }
            (PropKind::Align, PropValue::Text(align)) => {
                let code = match align.trim() {
                    "right" => 1,
                    "center" => 2,
                    _ => 0,
                };
                self.aligns.insert(id, align);
                unsafe {
                    ffi::rsf_haiku_set_align(key, code);
                }
            }
            (PropKind::Options, PropValue::Options(options)) => {
                self.options.insert(id, options);
                self.apply_options(id);
            }
            (PropKind::Tabs, PropValue::Options(tabs)) => {
                if matches!(widget_kind, Some(WidgetKind::Table) | Some(WidgetKind::Tree)) {
                    let rows: Vec<Vec<String>> =
                        tabs.iter().map(|label| vec![label.clone()]).collect();
                    self.apply_columns(id, &rows, false);
                } else {
                    self.options.insert(id, tabs);
                    self.apply_tabs(id);
                }
            }
            (PropKind::Tabs, PropValue::Rows(columns)) => {
                if matches!(widget_kind, Some(WidgetKind::Table) | Some(WidgetKind::Tree)) {
                    self.apply_columns(id, &columns, true);
                }
            }
            (PropKind::Rows, PropValue::Rows(rows)) => {
                if matches!(widget_kind, Some(WidgetKind::Table)) {
                    // Widget-backed rows arrive as empty inner vectors.
                    self.apply_rows(id, &rows);
                } else if widget_kind == Some(WidgetKind::Tree) {
                    self.apply_rows(id, &rows);
                }
            }
            (PropKind::Header, PropValue::Bool(show)) => {
                if matches!(widget_kind, Some(WidgetKind::Table) | Some(WidgetKind::Tree)) {
                    let entry = self.table_flags.entry(id).or_default();
                    entry.header = show;
                    self.send_table_flags(id);
                }
            }
            (PropKind::ShowGrid, PropValue::Bool(show)) => {
                if matches!(widget_kind, Some(WidgetKind::Table) | Some(WidgetKind::Tree)) {
                    let entry = self.table_flags.entry(id).or_default();
                    entry.show_grid = show;
                    self.send_table_flags(id);
                }
            }
            (PropKind::WordWrap, PropValue::Bool(wrap)) => {
                if matches!(widget_kind, Some(WidgetKind::Table) | Some(WidgetKind::Tree)) {
                    let entry = self.table_flags.entry(id).or_default();
                    entry.word_wrap = wrap;
                    self.send_table_flags(id);
                }
            }
            (PropKind::RowHeight, PropValue::Int(height)) => {
                if matches!(widget_kind, Some(WidgetKind::Table) | Some(WidgetKind::Tree)) {
                    let entry = self.table_flags.entry(id).or_default();
                    entry.row_height = height.clamp(1, i32::MAX as i64) as i32;
                    self.send_table_flags(id);
                }
            }
            (PropKind::NoSelection, PropValue::Bool(no_selection)) => {
                if matches!(widget_kind, Some(WidgetKind::Table) | Some(WidgetKind::Tree)) {
                    let entry = self.table_flags.entry(id).or_default();
                    entry.no_selection = no_selection;
                    if no_selection {
                        self.selections.remove(&id);
                        self.send_table_flags(id);
                        let previous = self.suppress_echo;
                        self.suppress_echo = true;
                        unsafe {
                            ffi::rsf_haiku_set_selection(key, std::ptr::null(), 0);
                        }
                        self.suppress_echo = previous;
                    } else {
                        self.send_table_flags(id);
                    }
                }
            }
            (PropKind::ScrollBar, PropValue::Bool(show)) => {
                if matches!(widget_kind, Some(WidgetKind::Table) | Some(WidgetKind::Tree)) {
                    let entry = self.table_flags.entry(id).or_default();
                    entry.scrollbar = show;
                    self.send_table_flags(id);
                }
            }
            (PropKind::SelectedIndex, PropValue::Int(index)) => {
                self.tab_selected.insert(id, index);
                self.apply_selected_index(id);
            }
            (PropKind::Selection, PropValue::Selection(rows)) => {
                let no_selection = self
                    .table_flags
                    .get(&id)
                    .map_or(false, |f| f.no_selection)
                    && matches!(widget_kind, Some(WidgetKind::Table) | Some(WidgetKind::Tree));
                if no_selection {
                    self.selections.insert(id, Vec::new());
                    let previous = self.suppress_echo;
                    self.suppress_echo = true;
                    unsafe {
                        ffi::rsf_haiku_set_selection(key, std::ptr::null(), 0);
                    }
                    self.suppress_echo = previous;
                } else {
                    // Keep the requested selection even if it is out of range
                    // for the current rows: a following Rows update re-applies
                    // and clamps it, and the native side filters stale indexes
                    // against the rows it currently holds.
                    self.selections.insert(id, rows.clone());
                    let irows: Vec<i32> = rows.iter().map(|&r| r as i32).collect();
                    let previous = self.suppress_echo;
                    self.suppress_echo = true;
                    unsafe {
                        ffi::rsf_haiku_set_selection(
                            key,
                            if irows.is_empty() {
                                std::ptr::null()
                            } else {
                                irows.as_ptr()
                            },
                            irows.len() as i32,
                        );
                    }
                    self.suppress_echo = previous;
                }
            }
            (PropKind::Flat, PropValue::Bool(flat)) => unsafe {
                ffi::rsf_haiku_set_flat(key, if flat { 1 } else { 0 });
            },
            (PropKind::Down, PropValue::Bool(down)) => unsafe {
                ffi::rsf_haiku_set_down(key, if down { 1 } else { 0 });
            },
            (PropKind::Default, PropValue::Bool(default)) => {
                if widget_kind == Some(WidgetKind::Button) {
                    let handle = self
                        .tree_windows
                        .get(&id.tree())
                        .copied()
                        .unwrap_or(self.main_window);
                    if default {
                        if let Some(previous) = self.default_buttons.insert(handle, id) {
                            if previous != id {
                                if let Some(&previous_key) = self.id_to_key.get(&previous) {
                                    unsafe {
                                        ffi::rsf_haiku_set_default(previous_key, 0);
                                    }
                                }
                            }
                        }
                    } else if self.default_buttons.get(&handle) == Some(&id) {
                        self.default_buttons.remove(&handle);
                    }
                    unsafe {
                        ffi::rsf_haiku_set_default(key, if default { 1 } else { 0 });
                    }
                }
            }
            (PropKind::Tooltip, PropValue::Text(text)) => {
                let c = support::cstring(&text);
                unsafe {
                    ffi::rsf_haiku_set_tooltip(key, c.as_ptr());
                }
            }
            (PropKind::Min, value) => match widget_kind {
                Some(WidgetKind::Slider)
                | Some(WidgetKind::SpinBox)
                | Some(WidgetKind::ScrollBar) => {
                    if let Some(v) = as_i64(&value) {
                        let entry = self.int_ranges.entry(id).or_insert((0, 99));
                        entry.0 = v;
                        if entry.1 < v {
                            entry.1 = v;
                        }
                        self.sync_int_display(id);
                    }
                }
                Some(WidgetKind::ProgressBar) => {
                    if let Some(v) = as_i64(&value) {
                        let entry = self.int_ranges.entry(id).or_insert((0, 100));
                        entry.0 = v;
                        if entry.1 < v {
                            entry.1 = v;
                        }
                        self.sync_int_display(id);
                    }
                }
                Some(WidgetKind::DoubleSpinBox) => {
                    if let Some(v) = as_f64(&value) {
                        let entry = self.float_ranges.entry(id).or_insert((0.0, 99.99));
                        entry.0 = v;
                        if entry.1 < v {
                            entry.1 = v;
                        }
                        self.sync_float_display(id);
                    }
                }
                _ => {}
            },
            (PropKind::Max, value) => match widget_kind {
                Some(WidgetKind::Slider)
                | Some(WidgetKind::SpinBox)
                | Some(WidgetKind::ScrollBar) => {
                    if let Some(v) = as_i64(&value) {
                        let entry = self.int_ranges.entry(id).or_insert((0, 99));
                        entry.1 = v.max(entry.0);
                        self.sync_int_display(id);
                    }
                }
                Some(WidgetKind::ProgressBar) => {
                    if let Some(v) = as_i64(&value) {
                        let entry = self.int_ranges.entry(id).or_insert((0, 100));
                        entry.1 = v.max(entry.0);
                        self.sync_int_display(id);
                    }
                }
                Some(WidgetKind::DoubleSpinBox) => {
                    if let Some(v) = as_f64(&value) {
                        let entry = self.float_ranges.entry(id).or_insert((0.0, 99.99));
                        entry.1 = v.max(entry.0);
                        self.sync_float_display(id);
                    }
                }
                _ => {}
            },
            (PropKind::Value, value) => match widget_kind {
                Some(WidgetKind::Slider)
                | Some(WidgetKind::SpinBox)
                | Some(WidgetKind::ScrollBar) => {
                    if let Some(v) = as_i64(&value) {
                        self.requested_int_values.insert(id, v);
                        let previous = self.suppress_echo;
                        self.suppress_echo = true;
                        self.sync_int_display(id);
                        self.suppress_echo = previous;
                    }
                }
                Some(WidgetKind::DoubleSpinBox) => {
                    if let Some(v) = as_f64(&value) {
                        self.requested_float_values.insert(id, v);
                        let previous = self.suppress_echo;
                        self.suppress_echo = true;
                        self.sync_float_display(id);
                        self.suppress_echo = previous;
                    }
                }
                _ => {}
            },
            (PropKind::Progress, value) => {
                if widget_kind == Some(WidgetKind::ProgressBar) {
                    if let Some(v) = as_i64(&value) {
                        self.progress_values.insert(id, v);
                        self.sync_int_display(id);
                    }
                }
            }
            (PropKind::Decimals, PropValue::Int(decimals)) => {
                if widget_kind == Some(WidgetKind::DoubleSpinBox) {
                    self.decimals.insert(id, decimals.clamp(0, 20) as i32);
                    self.sync_float_display(id);
                }
            }
            (PropKind::PageStep, PropValue::Int(step)) => {
                if widget_kind == Some(WidgetKind::ScrollBar) {
                    let step = step.max(1);
                    self.scroll_bars
                        .entry(id)
                        .or_insert(ScrollBarState {
                            horizontal: false,
                            page_step: 10,
                        })
                        .page_step = step;
                    self.sync_int_display(id);
                }
            }
            (PropKind::Orientation, PropValue::Bool(horizontal)) => {
                if widget_kind == Some(WidgetKind::ScrollBar) {
                    let state = self.scroll_bars.entry(id).or_insert(ScrollBarState {
                        horizontal: false,
                        page_step: 10,
                    });
                    state.horizontal = horizontal;
                    self.sync_int_display(id);
                } else if widget_kind == Some(WidgetKind::Splitter) {
                    let mut clear_nodes = Vec::new();
                    if let Some(state) = self.splitter.states.get_mut(&id) {
                        state.horizontal = horizontal;
                        state.positioned = false;
                        state.weights.clear();
                        state.divider_positions.clear();
                        clear_nodes.extend(state.panes.iter().copied());
                    }
                    clear_nodes.extend(self.logical_descendants(id));
                    for node in clear_nodes {
                        self.splitter.pane_core_rects.remove(&node);
                        self.splitter.pane_rects.remove(&node);
                        self.splitter.rel_rects.remove(&node);
                    }
                    unsafe {
                        ffi::rsf_haiku_set_orientation(key, if horizontal { 1 } else { 0 });
                    }
                }
            }
            (PropKind::TextVisible, PropValue::Bool(visible)) => {
                if widget_kind == Some(WidgetKind::ProgressBar) {
                    unsafe {
                        ffi::rsf_haiku_set_text_visible(key, if visible { 1 } else { 0 });
                    }
                }
            }
            (PropKind::Focus, PropValue::Bool(focused)) => {
                if focused {
                    if widget_kind.map_or(false, is_focusable_kind) {
                        self.pending_focus = Some(id);
                        self.try_apply_pending_focus();
                    }
                } else if self.pending_focus == Some(id) {
                    self.pending_focus = None;
                }
            }
            (PropKind::Canvas, PropValue::Canvas(w, h, commands)) => {
                let theme = crate::theme::cached_shared();
                let (ops, text, data) = support::build_canvas_ops(&commands, theme.as_ref());
                unsafe {
                    ffi::rsf_haiku_set_canvas(
                        key,
                        w,
                        h,
                        ops.as_ptr(),
                        ops.len() as i32,
                        text.as_ptr() as *const c_char,
                        text.len() as i32,
                        data.as_ptr(),
                        data.len() as i32,
                    );
                }
            }
            _ => {}
        }
    }

    fn try_apply_pending_focus(&mut self) {
        let Some(id) = self.pending_focus else {
            return;
        };
        let Some(&kind) = self.kinds.get(&id) else {
            self.pending_focus = None;
            return;
        };
        if !is_focusable_kind(kind) {
            self.pending_focus = None;
            return;
        }
        if !self.effective_visible(id) {
            return;
        }
        let window_handle = self
            .tree_windows
            .get(&id.tree())
            .copied()
            .unwrap_or(self.main_window);
        let on_screen = self
            .window_stack
            .iter()
            .find(|entry| entry.handle == window_handle)
            .map(|entry| entry.on_screen)
            .unwrap_or(false);
        if !on_screen {
            return;
        }
        if let Some(&key) = self.id_to_key.get(&id) {
            self.pending_focus = None;
            unsafe {
                ffi::rsf_haiku_focus_widget(key);
            }
        }
    }

    fn pump_app_messages(&mut self) {
        unsafe {
            ffi::rsf_haiku_pump_app_messages();
        }
    }

    fn pump_synthetic_events(&mut self) {
        let mut rounds = 0;
        while let Some((id, event)) = self.synthetic_events.pop_front() {
            if self.dropping {
                break;
            }
            self.queue_or_fire_event(id, event);
            rounds += 1;
            if rounds >= 256 {
                break;
            }
        }
    }

    fn pump_pending_native(&mut self, limit: usize) {
        let mut event = HaikuEvent::default();
        let mut count = 0;
        while count < limit {
            let got = unsafe { ffi::rsf_haiku_wait_event(&mut event, 0) };
            if got != 1 {
                break;
            }
            self.handle_native_event(event);
            count += 1;
            if self.quitting || self.dropping {
                break;
            }
        }
    }

    fn handle_native_event(&mut self, event: HaikuEvent) {
        match event.kind {
            RSF_EV_WAKE | RSF_EV_NONE => {}
            RSF_EV_CLICKED => {
                if let Some(&id) = self.key_to_id.get(&event.node) {
                    if self.suppress_echo {
                        return;
                    }
                    self.queue_or_fire_event(id, Event::Clicked);
                }
            }
            RSF_EV_KEY_DOWN => self.handle_key_event(event),
            RSF_EV_WINDOW_CLOSE => self.handle_window_close(event.window),
            RSF_EV_WINDOW_RESIZED => {
                self.handle_window_resize(event.window, event.width, event.height)
            }
            RSF_EV_APP_QUIT => self.quitting = true,
            RSF_EV_TEXT_CHANGED => self.handle_text_changed(event.node),
            RSF_EV_RICH_CHANGED => self.handle_rich_changed(event.node),
            RSF_EV_COMMIT => self.handle_commit(event.node),
            RSF_EV_TOGGLED => {
                if let Some(&id) = self.key_to_id.get(&event.node) {
                    if self.suppress_echo {
                        return;
                    }
                    self.queue_or_fire_event(id, Event::CheckToggled(event.flags != 0));
                }
            }
            RSF_EV_SELECTION_CHANGED => self.handle_selection_changed(event.node),
            RSF_EV_ROW_CLICKED => {
                if let Some(&id) = self.key_to_id.get(&event.node) {
                    if event.ival >= 0 {
                        self.queue_or_fire_event(id, Event::RowClicked(event.ival as usize));
                    }
                }
            }
            RSF_EV_ROW_DOUBLE_CLICKED => {
                if let Some(&id) = self.key_to_id.get(&event.node) {
                    if event.ival >= 0 {
                        self.queue_or_fire_event(
                            id,
                            Event::RowDoubleClicked(event.ival as usize),
                        );
                    }
                }
            }
            RSF_EV_HEADER_CLICKED => {
                if let Some(&id) = self.key_to_id.get(&event.node) {
                    if event.ival >= 0 {
                        self.queue_or_fire_event(
                            id,
                            Event::HeaderClicked(event.ival as usize),
                        );
                    }
                }
            }
            RSF_EV_CONTEXT_REQUEST => {
                if let Some(&id) = self.key_to_id.get(&event.node) {
                    self.queue_or_fire_event(
                        id,
                        Event::ContextMenuRequest {
                            row: if event.ival >= 0 {
                                Some(event.ival as usize)
                            } else {
                                None
                            },
                            x: Some(event.x),
                            y: Some(event.y),
                        },
                    );
                }
            }
            RSF_EV_SHORTCUT => {
                if let Some(&id) = self.key_to_id.get(&event.node) {
                    let len = (event.text_len.max(0) as usize).min(event.text.len());
                    let action = String::from_utf8_lossy(&event.text[..len]).into_owned();
                    self.queue_or_fire_event(id, Event::Shortcut(action));
                }
            }
            RSF_EV_MENU_ACTION => {
                if let Some(&id) = self.key_to_id.get(&event.node) {
                    let len = (event.text_len.max(0) as usize).min(event.text.len());
                    let action = String::from_utf8_lossy(&event.text[..len]).into_owned();
                    self.queue_or_fire_event(id, Event::MenuAction(action));
                }
            }
            RSF_EV_DIALOG_DONE => {
                self.service_done.insert(event.node, event.flags != 0);
            }
            RSF_EV_VALUE_CHANGED => self.handle_int_value_changed(event.node, event.ival),
            RSF_EV_VALUE_CHANGED_FLOAT => {
                self.handle_float_value_changed(event.node, event.dval)
            }
            RSF_EV_TAB_CHANGED => {
                if let Some(&id) = self.key_to_id.get(&event.node) {
                    let index = event.x;
                    self.tab_selected.insert(id, index as i64);
                    if !self.suppress_echo {
                        self.queue_or_fire_event(id, Event::TabChanged(index.max(0) as usize));
                    }
                }
            }
            RSF_EV_COMBO_CHANGED => self.handle_combo_changed(event.node, event.x),
            RSF_EV_FOCUS => {
                if let Some(&id) = self.key_to_id.get(&event.node) {
                    if self.kinds.get(&id) == Some(&WidgetKind::SelfDrawn) {
                        self.queue_or_fire_event(
                            id,
                            Event::Input(InputEvent::Focus(event.focused != 0)),
                        );
                    }
                }
            }
            RSF_EV_MOUSE_DOWN
            | RSF_EV_MOUSE_UP
            | RSF_EV_MOUSE_MOVE
            | RSF_EV_MOUSE_WHEEL => self.handle_pointer_event(event),
            RSF_EV_IME_PREEDIT | RSF_EV_IME_COMMIT => self.handle_ime_event(event),
            _ => {}
        }
    }

    fn handle_ime_event(&mut self, event: HaikuEvent) {
        let Some(&id) = self.key_to_id.get(&event.node) else {
            return;
        };
        if self.kinds.get(&id) != Some(&WidgetKind::SelfDrawn) {
            return;
        }
        let len = (event.text_len.max(0) as usize).min(event.text.len());
        let text = String::from_utf8_lossy(&event.text[..len]).into_owned();
        if event.kind == RSF_EV_IME_COMMIT {
            if !text.is_empty() {
                self.queue_or_fire_event(id, Event::Input(InputEvent::Text(text)));
            }
        } else {
            self.queue_or_fire_event(
                id,
                Event::Input(InputEvent::Preedit {
                    text: text.clone(),
                    cursor: if text.is_empty() { None } else { Some(text.chars().count()) },
                }),
            );
        }
    }

    fn handle_pointer_event(&mut self, event: HaikuEvent) {
        let Some(&id) = self.key_to_id.get(&event.node) else {
            return;
        };
        match self.kinds.get(&id).copied() {
            Some(WidgetKind::Splitter) => self.handle_splitter_mouse(id, &event),
            Some(WidgetKind::SelfDrawn) => {
                let input = match event.kind {
                    RSF_EV_MOUSE_DOWN => InputEvent::MouseDown {
                        x: event.x,
                        y: event.y,
                        button: match event.button {
                            0 => MouseButton::Left,
                            1 => MouseButton::Right,
                            2 => MouseButton::Middle,
                            _ => MouseButton::Other,
                        },
                    },
                    RSF_EV_MOUSE_UP => InputEvent::MouseUp {
                        x: event.x,
                        y: event.y,
                        button: match event.button {
                            0 => MouseButton::Left,
                            1 => MouseButton::Right,
                            2 => MouseButton::Middle,
                            _ => MouseButton::Other,
                        },
                    },
                    RSF_EV_MOUSE_MOVE => match event.flags {
                        0 => InputEvent::MouseEnter,
                        1 => InputEvent::MouseMove {
                            x: event.x,
                            y: event.y,
                        },
                        _ => InputEvent::MouseLeave,
                    },
                    RSF_EV_MOUSE_WHEEL => InputEvent::Wheel {
                        x: event.x,
                        y: event.y,
                        delta_x: event.width,
                        delta_y: event.height,
                    },
                    _ => return,
                };
                self.queue_or_fire_event(id, Event::Input(input));
            }
            _ => {}
        }
    }

    fn handle_text_changed(&mut self, node: u64) {
        let Some(&id) = self.key_to_id.get(&node) else {
            return;
        };
        let kind = match self.kinds.get(&id).copied() {
            Some(kind) => kind,
            None => return,
        };
        match kind {
            WidgetKind::TextField | WidgetKind::TextArea => {
                let text = self.read_widget_text(id);
                if self.texts.get(&id) == Some(&text) {
                    return;
                }
                self.texts.insert(id, text.clone());
                if !self.suppress_echo {
                    self.queue_or_fire_event(id, Event::TextChanged(text));
                }
            }
            WidgetKind::DatePicker => {
                let text = self.read_widget_text(id);
                let Some(date) = support::parse_date(&text) else {
                    return;
                };
                let iso = support::format_date(date);
                if text.trim() != iso {
                    return;
                }
                if self.texts.get(&id) == Some(&iso) {
                    return;
                }
                self.texts.insert(id, iso.clone());
                if !self.suppress_echo {
                    self.queue_or_fire_event(id, Event::TextChanged(iso));
                }
            }
            WidgetKind::TimePicker => {
                let text = self.read_widget_text(id);
                if !strict_time_text(&text) {
                    return;
                }
                let Some(time) = support::parse_time(&text) else {
                    return;
                };
                let formatted = support::format_time(time);
                if self.texts.get(&id) == Some(&formatted) {
                    return;
                }
                self.time_values.insert(id, time);
                self.texts.insert(id, formatted.clone());
                if !self.suppress_echo {
                    self.queue_or_fire_event(id, Event::TextChanged(formatted));
                }
            }
            _ => {}
        }
    }

    fn handle_rich_changed(&mut self, node: u64) {
        let Some(&id) = self.key_to_id.get(&node) else {
            return;
        };
        if self.kinds.get(&id) != Some(&WidgetKind::RichTextArea) {
            return;
        }
        let html = self.read_rich_html(id);
        if self.texts.get(&id) == Some(&html) {
            return;
        }
        self.texts.insert(id, html.clone());
        if !self.suppress_echo {
            self.queue_or_fire_event(id, Event::TextChanged(html));
        }
    }

    fn handle_commit(&mut self, node: u64) {
        let Some(&id) = self.key_to_id.get(&node) else {
            return;
        };
        let kind = match self.kinds.get(&id).copied() {
            Some(kind) => kind,
            None => return,
        };
        let text = self.read_widget_text(id);
        match kind {
            WidgetKind::DatePicker => {
                if let Some(date) = support::parse_date(&text) {
                    let iso = support::format_date(date);
                    let c = support::cstring(&iso);
                    if let Some(&key) = self.id_to_key.get(&id) {
                        unsafe {
                            ffi::rsf_haiku_set_text(key, c.as_ptr());
                        }
                    }
                    if self.texts.get(&id) != Some(&iso) {
                        self.texts.insert(id, iso.clone());
                        if !self.suppress_echo {
                            self.queue_or_fire_event(id, Event::TextChanged(iso));
                        }
                    }
                } else {
                    let fallback = self
                        .texts
                        .get(&id)
                        .and_then(|s| support::parse_date(s))
                        .map(support::format_date)
                        .unwrap_or_default();
                    let c = support::cstring(&fallback);
                    if let Some(&key) = self.id_to_key.get(&id) {
                        unsafe {
                            ffi::rsf_haiku_set_text(key, c.as_ptr());
                        }
                    }
                }
            }
            WidgetKind::TimePicker => {
                if let Some(time) = support::parse_time(&text) {
                    let formatted = support::format_time(time);
                    self.time_values.insert(id, time);
                    let changed = self.texts.get(&id) != Some(&formatted);
                    let c = support::cstring(&formatted);
                    if let Some(&key) = self.id_to_key.get(&id) {
                        unsafe {
                            ffi::rsf_haiku_set_text(key, c.as_ptr());
                        }
                    }
                    if changed {
                        self.texts.insert(id, formatted.clone());
                        if !self.suppress_echo {
                            self.queue_or_fire_event(id, Event::TextChanged(formatted));
                        }
                    }
                } else {
                    let fallback = self
                        .time_values
                        .get(&id)
                        .copied()
                        .map(support::format_time)
                        .unwrap_or_else(|| "00:00:00".to_string());
                    let c = support::cstring(&fallback);
                    if let Some(&key) = self.id_to_key.get(&id) {
                        unsafe {
                            ffi::rsf_haiku_set_text(key, c.as_ptr());
                        }
                    }
                }
            }
            WidgetKind::SpinBox => {
                let (lo, hi) = self.int_ranges.get(&id).copied().unwrap_or((0, 99));
                let current = self
                    .requested_int_values
                    .get(&id)
                    .copied()
                    .unwrap_or(lo)
                    .clamp(lo.min(hi), lo.max(hi));
                if let Ok(parsed) = text.trim().parse::<i64>() {
                    let clamped = parsed.clamp(lo.min(hi), lo.max(hi));
                    self.requested_int_values.insert(id, clamped);
                    if let Some(&key) = self.id_to_key.get(&id) {
                        unsafe {
                            ffi::rsf_haiku_set_int_value(key, clamped as i32);
                        }
                    }
                    if clamped != current {
                        self.queue_or_fire_event(id, Event::ValueChanged(clamped));
                    }
                } else if let Some(&key) = self.id_to_key.get(&id) {
                    unsafe {
                        ffi::rsf_haiku_set_int_value(key, current as i32);
                    }
                }
            }
            WidgetKind::DoubleSpinBox => {
                let (lo, hi) = self.float_ranges.get(&id).copied().unwrap_or((0.0, 99.99));
                let current = self
                    .requested_float_values
                    .get(&id)
                    .copied()
                    .unwrap_or(lo)
                    .clamp(lo.min(hi), lo.max(hi));
                if let Ok(parsed) = text.trim().parse::<f64>() {
                    if parsed.is_finite() {
                        let clamped = parsed.clamp(lo.min(hi), lo.max(hi));
                        self.requested_float_values.insert(id, clamped);
                        if let Some(&key) = self.id_to_key.get(&id) {
                            unsafe {
                                ffi::rsf_haiku_set_float_value(key, clamped);
                            }
                        }
                        if (clamped - current).abs() > 1e-12 {
                            self.queue_or_fire_event(id, Event::ValueChangedFloat(clamped));
                        }
                        return;
                    }
                }
                if let Some(&key) = self.id_to_key.get(&id) {
                    unsafe {
                        ffi::rsf_haiku_set_float_value(key, current);
                    }
                }
            }
            _ => {}
        }
    }

    fn handle_selection_changed(&mut self, node: u64) {
        let Some(&id) = self.key_to_id.get(&node) else {
            return;
        };
        match self.kinds.get(&id).copied() {
            Some(WidgetKind::Table) | Some(WidgetKind::Tree) => {
                if self.suppress_echo {
                    return;
                }
                let selection = self.read_grid_selection(id);
                self.selections.insert(id, selection.clone());
                self.queue_or_fire_event(id, Event::SelectionChanged(selection));
            }
            _ => self.handle_list_selection(node),
        }
    }

    fn handle_list_selection(&mut self, node: u64) {
        let Some(&id) = self.key_to_id.get(&node) else {
            return;
        };
        if self.kinds.get(&id) != Some(&WidgetKind::ListBox) {
            return;
        }
        let Some(&key) = self.id_to_key.get(&id) else {
            return;
        };
        let mut rows = [0i32; 1];
        let count = unsafe { ffi::rsf_haiku_list_selected(key, rows.as_mut_ptr(), 1) };
        let selection: Vec<usize> = if count > 0 && rows[0] >= 0 {
            vec![rows[0] as usize]
        } else {
            Vec::new()
        };
        if self.suppress_echo {
            return;
        }
        self.selections.insert(id, selection.clone());
        self.queue_or_fire_event(id, Event::SelectionChanged(selection));
    }

    fn handle_int_value_changed(&mut self, node: u64, value: i64) {
        let Some(&id) = self.key_to_id.get(&node) else {
            return;
        };
        let kind = match self.kinds.get(&id).copied() {
            Some(kind) => kind,
            None => return,
        };
        match kind {
            WidgetKind::Slider | WidgetKind::SpinBox | WidgetKind::ScrollBar => {
                self.requested_int_values.insert(id, value);
                if !self.suppress_echo {
                    self.queue_or_fire_event(id, Event::ValueChanged(value));
                }
            }
            _ => {}
        }
    }

    fn handle_float_value_changed(&mut self, node: u64, value: f64) {
        let Some(&id) = self.key_to_id.get(&node) else {
            return;
        };
        if self.kinds.get(&id) == Some(&WidgetKind::DoubleSpinBox) {
            self.requested_float_values.insert(id, value);
            if !self.suppress_echo {
                self.queue_or_fire_event(id, Event::ValueChangedFloat(value));
            }
        }
    }

    fn handle_combo_changed(&mut self, node: u64, index: i32) {
        let Some(&id) = self.key_to_id.get(&node) else {
            return;
        };
        if self.kinds.get(&id) != Some(&WidgetKind::ComboBox) {
            return;
        }
        let text = if index < 0 {
            String::new()
        } else {
            self.options
                .get(&id)
                .and_then(|options| options.get(index as usize))
                .cloned()
                .unwrap_or_default()
        };
        self.texts.insert(id, text.clone());
        if !self.suppress_echo {
            self.queue_or_fire_event(id, Event::TextChanged(text));
        }
    }

    fn handle_window_close(&mut self, handle: u64) {
        let Some(entry) = self.window_stack.iter().find(|entry| entry.handle == handle) else {
            return;
        };
        if entry.is_main {
            self.quitting = true;
            return;
        }
        let node = entry.node;
        if let Some(session) = self
            .modal_stack
            .iter_mut()
            .rev()
            .find(|session| session.node == node)
        {
            if session.result.is_none() {
                session.result = Some(false);
            }
        }
        unsafe {
            ffi::rsf_haiku_hide_window(handle);
        }
    }

    fn handle_window_resize(&mut self, handle: u64, width: i32, height: i32) {
        if width <= 0 || height <= 0 {
            return;
        }
        let Some(idx) = self.window_stack.iter().position(|entry| entry.handle == handle) else {
            return;
        };
        if !self.window_stack[idx].on_screen {
            return;
        }
        if self.window_stack[idx].last_size == Some((width, height)) {
            return;
        }
        self.window_stack[idx].last_size = Some((width, height));
        let node = self.window_stack[idx].node;
        if !self.dropping {
            self.queue_or_fire_event(node, Event::Resized);
        }
    }

    fn handle_key_event(&mut self, event: HaikuEvent) {
        let Some(key) = decode_key(event.key, event.codepoint) else {
            return;
        };
        let shift = event.mods & RSF_MOD_SHIFT != 0;
        let ctrl = event.mods & RSF_MOD_CTRL != 0;
        let alt = event.mods & RSF_MOD_ALT != 0;
        let meta = event.mods & RSF_MOD_META != 0;

        if let Some(&id) = self.key_to_id.get(&event.node) {
            if self.kinds.get(&id) == Some(&WidgetKind::SelfDrawn) {
                let text = if event.text_len > 0 {
                    let len = (event.text_len as usize).min(event.text.len());
                    String::from_utf8_lossy(&event.text[..len]).into_owned()
                } else {
                    String::new()
                };
                let input = InputEvent::Key(KeyEvent {
                    key,
                    modifiers: InputModifiers {
                        ctrl,
                        shift,
                        alt,
                        meta,
                    },
                    text,
                    repeat: event.flags != 0,
                });
                self.queue_or_fire_event(id, Event::Input(input));
                return;
            }
        }

        let Some(entry) = self.window_stack.iter().find(|entry| entry.handle == event.window)
        else {
            return;
        };
        if entry.is_main {
            return;
        }
        let node = entry.node;
        let is_modal = self
            .modal_stack
            .iter()
            .any(|session| session.node == node && session.result.is_none());
        if !is_modal {
            return;
        }
        let plain = !ctrl && !shift && !alt && !meta;
        if key == Key::Escape && plain {
            self.end_modal(false);
            return;
        }
        if key == Key::Enter && plain {
            if let Some(&button) = self.default_buttons.get(&event.window) {
                self.queue_or_fire_event(button, Event::Clicked);
            }
        }
    }

    fn modal_result_set(&self, handle: u64) -> bool {
        self.modal_stack
            .iter()
            .rev()
            .find(|session| session.handle == handle)
            .map_or(true, |session| session.result.is_some())
    }
}

fn decode_key(code: i32, codepoint: u32) -> Option<Key> {
    Some(match code {
        RSF_KEY_CHAR => {
            let ch = char::from_u32(codepoint)?;
            if ch.is_control() {
                return None;
            }
            Key::Char(ch)
        }
        RSF_KEY_DELETE => Key::Delete,
        RSF_KEY_ESCAPE => Key::Escape,
        RSF_KEY_ENTER => Key::Enter,
        RSF_KEY_TAB => Key::Tab,
        RSF_KEY_BACKSPACE => Key::Backspace,
        RSF_KEY_INSERT => Key::Insert,
        RSF_KEY_HOME => Key::Home,
        RSF_KEY_END => Key::End,
        RSF_KEY_PAGEUP => Key::PageUp,
        RSF_KEY_PAGEDOWN => Key::PageDown,
        RSF_KEY_LEFT => Key::Left,
        RSF_KEY_RIGHT => Key::Right,
        RSF_KEY_UP => Key::Up,
        RSF_KEY_DOWN => Key::Down,
        c if c >= RSF_KEY_F1 && c <= RSF_KEY_F12 => match c - RSF_KEY_F1 {
            0 => Key::F1,
            1 => Key::F2,
            2 => Key::F3,
            3 => Key::F4,
            4 => Key::F5,
            5 => Key::F6,
            6 => Key::F7,
            7 => Key::F8,
            8 => Key::F9,
            9 => Key::F10,
            10 => Key::F11,
            _ => Key::F12,
        },
        _ => return None,
    })
}

impl Default for HaikuBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for HaikuBackend {
    fn drop(&mut self) {
        self.dropping = true;
        self.wake_state.detach();
        unsafe {
            // Shutdown tears down C++-owned dialog/progress/tray/popup windows
            // before remaining parent windows, then clears every shim map.
            ffi::rsf_haiku_shutdown();
            ffi::rsf_haiku_clear_events();
        }
    }
}

impl Services for HaikuBackend {
    fn push_updates(&mut self, updates: Vec<InboundUpdate>) {
        for update in updates {
            match update {
                InboundUpdate::Create { id, parent, kind } => {
                    self.create_node(id, parent, kind)
                }
                InboundUpdate::Destroy { id } => self.destroy_node(id),
                InboundUpdate::SetProp { id, prop: (kind, value) } => {
                    self.apply_prop(id, kind, value);
                }
                InboundUpdate::SetCell {
                    table,
                    child,
                    row,
                    column,
                } => {
                    self.table_cells.insert(child, (table, row, column));
                    if let (Some(&table_key), Some(&child_key)) =
                        (self.id_to_key.get(&table), self.id_to_key.get(&child))
                    {
                        unsafe {
                            ffi::rsf_haiku_set_cell(
                                table_key,
                                child_key,
                                row as i32,
                                column as i32,
                            );
                        }
                    }
                }
                InboundUpdate::SetShortcuts { id, shortcuts } => {
                    if shortcuts.is_empty() {
                        self.widget_shortcuts.remove(&id);
                    } else {
                        self.widget_shortcuts.insert(id, shortcuts.clone());
                    }
                    if let Some(&key) = self.id_to_key.get(&id) {
                        let (entries, actions) = support::encode_shortcuts(&shortcuts);
                        let c_actions = support::cstring(
                            &String::from_utf8_lossy(&actions),
                        );
                        unsafe {
                            ffi::rsf_haiku_set_widget_shortcuts(
                                key,
                                entries.as_ptr(),
                                (entries.len() / 5) as i32,
                                c_actions.as_ptr(),
                                c_actions.as_bytes().len() as i32,
                            );
                        }
                    }
                }
            }
        }
    }

    fn pull_updates(&mut self) -> Vec<OutboundUpdate> {
        std::mem::take(&mut self.pending_outbound)
    }

    fn process_events(&mut self) {
        self.pump_app_messages();
        self.pump_synthetic_events();
        self.pump_pending_native(1024);
        self.drain_deferred_events();
        self.pump_tick();
    }

    fn query(&self, id: EltId, what: QueryKind) -> (i32, i32) {
        let widget_kind = self.kinds.get(&id).copied();
        let text = self.texts.get(&id).cloned().unwrap_or_default();
        if let Some(&key) = self.id_to_key.get(&id) {
            let what_code = match what {
                QueryKind::SizeHint => 0,
                QueryKind::MinSizeHint => 1,
            };
            let (mut w, mut h) = (0i32, 0i32);
            let ok = unsafe {
                ffi::rsf_haiku_native_hint(key, what_code, &mut w, &mut h)
            };
            if ok == 1 && w > 0 && h >= 0 {
                return (w, h);
            }
        }
        support::fallback_query(widget_kind, &text, what)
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
        dialogs::get_clipboard_text()
    }

    fn show_context_menu(&mut self, items: &[MenuItem]) -> Option<usize> {
        dialogs::show_context_menu(self, items)
    }

    fn color_dialog(&mut self, initial: Color) -> Option<Color> {
        dialogs::color_dialog(self, initial)
    }

    fn font_dialog(&mut self, initial: Font) -> Option<Font> {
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
        dialogs::progress_dialog_cancelled(self, id)
    }

    fn progress_dialog_close(&mut self, id: u64) -> bool {
        dialogs::progress_dialog_close(self, id)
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
        let entry = self.window_stack.last()?;
        if !entry.on_screen {
            return None;
        }
        if let Some((w, h)) = entry.last_size {
            if w > 0 && h > 0 {
                return Some((w, h));
            }
        }
        let (mut w, mut h) = (0i32, 0i32);
        let ok = unsafe {
            ffi::rsf_haiku_window_content_size(entry.handle, &mut w, &mut h)
        };
        if ok == 1 && w > 0 && h > 0 {
            Some((w, h))
        } else {
            None
        }
    }

    fn wake(&self) {
        let key = crate::ports::active::active_tree_opt()
            .map_or(0, |tree| tree as usize);
        if self.wake_state.mark_pending(key) {
            unsafe {
                ffi::rsf_haiku_post_wake();
            }
        }
    }

    fn waker(&self) -> crate::mpsc::Waker {
        let state = Arc::clone(&self.wake_state);
        let tree_key = crate::ports::active::active_tree_opt()
            .map_or(0, |tree| tree as usize);
        crate::mpsc::Waker::new(move || {
            if state.dead.load(Ordering::SeqCst) {
                return;
            }
            if state.mark_pending(tree_key) {
                unsafe {
                    ffi::rsf_haiku_post_wake();
                }
            }
        })
    }

    fn exec_modal(&mut self, id: EltId) -> bool {
        if self.snapshot_path.is_some() {
            eprintln!("rsfusion: snapshot: exec_modal skipped");
            return false;
        }
        let Some(pos) = self.window_stack.iter().position(|entry| entry.node == id) else {
            return false;
        };
        if self.window_stack[pos].is_main {
            return false;
        }
        let handle = self.window_stack[pos].handle;
        let desired = self.window_stack[pos].desired_content_size;
        if let Some((w, h)) = desired {
            unsafe {
                ffi::rsf_haiku_resize_window(handle, w, h);
            }
        }
        self.window_stack[pos].on_screen = true;
        unsafe {
            ffi::rsf_haiku_show_window(handle);
        }
        let (mut w, mut h) = (0i32, 0i32);
        let ok = unsafe { ffi::rsf_haiku_window_content_size(handle, &mut w, &mut h) };
        if ok == 1 && w > 0 && h > 0 {
            if let Some(entry) = self.window_stack.iter_mut().find(|e| e.handle == handle) {
                entry.last_size = Some((w, h));
            }
        }
        self.modal_stack.push(ModalSession {
            node: id,
            handle,
            result: None,
        });
        if self
            .pending_focus
            .map_or(false, |focus| focus.tree() != id.tree())
        {
            self.pending_focus = None;
        }
        if self.pending_focus.is_none() {
            let mut candidates: Vec<EltId> = self
                .kinds
                .iter()
                .filter_map(|(&node, &kind)| {
                    if node.tree() == id.tree()
                        && is_focusable_kind(kind)
                        && self.effective_visible(node)
                    {
                        Some(node)
                    } else {
                        None
                    }
                })
                .collect();
            candidates.sort_by_key(|node| node.raw());
            if let Some(first) = candidates.first() {
                self.pending_focus = Some(*first);
            }
        }
        self.try_apply_pending_focus();

        while !self.quitting && !self.dropping && !self.modal_result_set(handle) {
            self.pump_app_messages();
            self.pump_synthetic_events();
            self.drain_deferred_events();
            self.pump_tick();
            if self.quitting || self.dropping || self.modal_result_set(handle) {
                break;
            }
            let mut event = HaikuEvent::default();
            let got = unsafe { ffi::rsf_haiku_wait_event(&mut event, 0) };
            if got == 1 {
                self.handle_native_event(event);
                continue;
            }
            let got = unsafe { ffi::rsf_haiku_wait_event(&mut event, 20) };
            if got == 1 {
                self.handle_native_event(event);
            }
        }

        let result = if let Some(index) = self
            .modal_stack
            .iter()
            .rposition(|session| session.handle == handle)
        {
            self.modal_stack.remove(index).result.unwrap_or(false)
        } else {
            false
        };
        if let Some(entry) = self.window_stack.iter_mut().find(|e| e.handle == handle) {
            entry.on_screen = false;
        }
        unsafe {
            ffi::rsf_haiku_hide_window(handle);
        }
        if let Some(active) = crate::ports::active::active_tree_opt() {
            if !self.is_main_tree(active) {
                self.wake_state.remove_pending(active as usize);
            }
        }
        if self
            .pending_focus
            .map_or(false, |focus| focus.tree() == id.tree())
        {
            self.pending_focus = None;
        }
        result
    }

    fn end_modal(&mut self, accept: bool) {
        if let Some(session) = self.modal_stack.last_mut() {
            if session.result.is_none() {
                session.result = Some(accept);
            }
            let handle = session.handle;
            unsafe {
                ffi::rsf_haiku_hide_window(handle);
            }
        }
    }

    fn install_shortcuts(&mut self, root: EltId, shortcuts: &[Shortcut]) {
        let handle = self
            .window_stack
            .last()
            .map(|entry| entry.handle)
            .unwrap_or(self.main_window);
        let empty = {
            let sets = self.window_shortcuts.entry(handle).or_default();
            sets.retain(|(existing_root, _)| *existing_root != root);
            if !shortcuts.is_empty() {
                sets.push((root, shortcuts.to_vec()));
            }
            sets.is_empty()
        };
        if empty {
            self.window_shortcuts.remove(&handle);
        }
        if let Some(&root_key) = self.id_to_key.get(&root) {
            let (entries, actions) = support::encode_shortcuts(shortcuts);
            let c_actions =
                support::cstring(&String::from_utf8_lossy(&actions));
            unsafe {
                ffi::rsf_haiku_set_window_shortcuts(
                    handle,
                    root_key,
                    entries.as_ptr(),
                    (entries.len() / 5) as i32,
                    c_actions.as_ptr(),
                    c_actions.as_bytes().len() as i32,
                );
            }
        }
    }

    fn install_menu_bar(&mut self, root: EltId, entries: &[crate::menu::MenuBarEntry]) {
        if let Some(&root_key) = self.id_to_key.get(&root) {
            chrome::install_menu_bar(self.main_window, root_key, entries);
        }
    }

    fn install_tool_bar(&mut self, root: EltId, config: &crate::toolbar::ToolBarConfig) {
        if let Some(&root_key) = self.id_to_key.get(&root) {
            chrome::install_tool_bar(self.main_window, root_key, config);
        }
    }

    fn install_tray_icon(&mut self, root: EltId, config: &crate::tray::TrayIconConfig) {
        if let Some(&root_key) = self.id_to_key.get(&root) {
            chrome::install_tray_icon(self.main_window, root_key, config);
        }
    }

    fn quit(&mut self) {
        self.quitting = true;
        unsafe {
            ffi::rsf_haiku_post_wake();
        }
    }
}

impl Backend for HaikuBackend {
    fn set_event_handler<F>(&mut self, f: F)
    where
        F: FnMut(&mut HaikuBackend, EltId, Event) + 'static,
    {
        self.event_handler = Some(Box::new(f));
    }

    fn unmask_event(&mut self, _id: EltId, _kind: EventKind) {}

    fn set_window_icon(&mut self, name: &str) {
        if let Some(bytes) = crate::icon::icon_bytes(name) {
            if !bytes.is_empty() {
                unsafe {
                    ffi::rsf_haiku_set_window_icon(
                        self.main_window,
                        bytes.as_ptr(),
                        bytes.len() as i32,
                    );
                }
            }
        }
    }

    fn show_window(&mut self) {
        self.record_main_tree();
        let Some(idx) = self.window_stack.iter().position(|entry| entry.is_main) else {
            return;
        };
        let handle = self.window_stack[idx].handle;
        unsafe {
            ffi::rsf_haiku_show_window(handle);
        }
        let (mut w, mut h) = (0i32, 0i32);
        let ok = unsafe { ffi::rsf_haiku_window_content_size(handle, &mut w, &mut h) };
        if let Some(entry) = self.window_stack.get_mut(idx) {
            entry.on_screen = true;
            if ok == 1 && w > 0 && h > 0 {
                entry.last_size = Some((w, h));
            } else if let Some((dw, dh)) = entry.desired_content_size {
                entry.last_size = Some((dw, dh));
            }
        }
        let tree = self.window_stack[idx].node.tree();
        if self
            .pending_focus
            .map_or(false, |focus| focus.tree() != tree)
        {
            self.pending_focus = None;
        }
        if self.pending_focus.is_none() {
            let mut candidates: Vec<EltId> = self
                .kinds
                .iter()
                .filter_map(|(&node, &kind)| {
                    (node.tree() == tree
                        && kind == WidgetKind::SelfDrawn
                        && self.effective_visible(node))
                    .then_some(node)
                })
                .collect();
            candidates.sort_by_key(|node| node.raw());
            if let Some(first) = candidates.first() {
                self.pending_focus = Some(*first);
            }
        }
        self.try_apply_pending_focus();
    }

    fn run_event_loop(&mut self) {
        if self.main_tree.is_none() {
            self.record_main_tree();
        }
        self.event_loop_started = true;
        if self.snapshot_path.is_some() {
            self.snapshot_started = Some(std::time::Instant::now());
        }
        while !self.quitting && !self.dropping {
            self.pump_app_messages();
            self.pump_synthetic_events();
            self.drain_deferred_events();
            self.pump_tick();
            if self.quitting || self.dropping {
                break;
            }
            if let Some(path) = self.snapshot_path.clone() {
                if !self.snapshot_done {
                    let started = *self
                        .snapshot_started
                        .get_or_insert_with(std::time::Instant::now);
                    let delay = self.snapshot_delay_ms as u64;
                    if started.elapsed() >= std::time::Duration::from_millis(delay) {
                        let c_path = support::cstring(&path.to_string_lossy());
                        let ok = unsafe {
                            ffi::rsf_haiku_snapshot_window(
                                self.main_window,
                                c_path.as_ptr(),
                            )
                        };
                        let deadline = delay + 2500;
                        if ok == 1
                            || started.elapsed()
                                >= std::time::Duration::from_millis(deadline)
                        {
                            if ok != 1 {
                                eprintln!("rsfusion: snapshot capture failed");
                            }
                            self.snapshot_done = true;
                            self.quitting = true;
                            break;
                        }
                    }
                }
            }
            let mut event = HaikuEvent::default();
            let got = unsafe { ffi::rsf_haiku_wait_event(&mut event, 0) };
            if got == 1 {
                self.handle_native_event(event);
                continue;
            }
            let got = unsafe { ffi::rsf_haiku_wait_event(&mut event, 20) };
            if got == 1 {
                self.handle_native_event(event);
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
        assert!(state.mark_pending(0));
        assert!(!state.mark_pending(0));
        state.set_main_tree(42);
        assert!(state.take_pending_for(42));
        assert!(state.mark_pending(7));
        assert!(!state.take_pending_for(42));
        assert!(state.take_pending_for(7));
        state.detach();
        assert!(!state.mark_pending(9));
    }
}
