//! Native Android backend for rsfusion.
//!
//! Structure:
//! - The rsfusion core runs on a dedicated Rust thread started by the minimal
//!   Java host harness. This module never touches Android Views directly; all
//!   view work crosses the JNI bridge in `bridge` and is marshalled onto the
//!   Java UI thread through the `AndroidHost` task trampoline.
//! - Java input/layout callbacks only enqueue `NativeEvent`s into the shared
//!   queue (`bridge::SharedState`) and wake this thread's condition variable.
//!   `run_event_loop` drains that queue and dispatches events into the active
//!   view/tree on the Rust thread, exactly like the desktop ports.
//! - The event pump is deliberately separable from the main loop: `exec_modal`
//!   blocks waiting on a modal result while still calling the pump for incoming
//!   events. The Java UI thread stays responsive because Java callbacks never
//!   wait on Rust.
//!
//! Geometry is carried in density-independent units (dp) by the shared layout
//! engine. The port converts dp to pixels when applying geometry and converts
//! native measurements (px) back to dp for size hints using the density the
//! Java host reports at startup.
//!
//! Panic safety: every event handler invocation is wrapped in
//! `panic_guard::catch_handler`; exported JNI entry points live in the harness
//! and have the same guards. No Rust panic may unwind across JNI.

mod android_api;
mod bridge;
mod chrome;
mod dialogs;
mod dialogs_ui;
mod jni_support;
mod runtime;
mod support;
mod theme;
mod widgets;

use crate::canvas::{FontMetrics, FontSpec};
use crate::menu::MenuItem;
use crate::ports::{Backend, MsgBoxKind, Services};
use crate::tree::{EltId, Event, EventKind, InboundUpdate, OutboundUpdate, WidgetKind};
use crate::types::*;
use self::support::{guard_if, guard_some, guard_some_ret, if_err, if_some, when};
use bridge::NativeEvent;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

fn android_measure_text(font: &FontSpec, text: &str) -> (i32, i32) {
    if let Some(host) = bridge::current_core_host() {
        let family = font.family.clone();
        let text = text.to_string();
        let size = font.size as f32;
        let bold = font.bold;
        let italic = font.italic;
        let underline = font.underline;
        if let Ok((width_px, height_px)) = host.call_ui(move |env, host| {
            android_api::measure_text_px(env, host, &family, size, bold, italic, underline, &text)
        }) {
            let density = host.density;
            return (support::px_to_dp_ceil(width_px as f64, density), support::px_to_dp_ceil(height_px as f64, density),
            );
        }
    }
    let metrics = FontMetrics::fallback(font);
    let char_w = if font.family.eq_ignore_ascii_case("monospace") { (font.size.max(12) * 8 / 14).max(1) } else {
        (font.size.max(12) * 7 / 12).max(1)
    };
    (text.chars().count() as i32 * char_w, metrics.height)
}

fn android_font_metrics(font: &FontSpec) -> FontMetrics {
    if let Some(host) = bridge::current_core_host() {
        let family = font.family.clone();
        let size = font.size as f32;
        let bold = font.bold;
        let italic = font.italic;
        let underline = font.underline;
        if let Ok((height_px, ascent_px, descent_px)) = host.call_ui(move |env, host| {
            android_api::font_metrics_px(env, host, &family, size, bold, italic, underline)
        }) {
            let density = host.density;
            let height = support::px_to_dp_ceil(height_px as f64, density).max(1);
            let ascent = support::px_to_dp_ceil(ascent_px as f64, density);
            let descent = support::px_to_dp_ceil(descent_px as f64, density);
            return FontMetrics {
                height: height.max(ascent + descent), ascent, descent,
            };
        }
    }
    FontMetrics::fallback(font)
}

/// Initialize the JNI bridge from the harness's fixed `nativeStart` export.
/// Called on the Java UI thread before the Rust core thread is spawned. Returns
/// the fresh session id that binds this host to one core run.
pub fn init_bridge(env: &mut jni::JNIEnv<'_>, ui: &jni::objects::JObject<'_>) -> Result<u64, String> {
    bridge::init(env, ui)
}

/// Bind the calling Rust core thread to the host session returned by
/// [`init_bridge`]. Called by the harness before the example's `main()`.
pub fn enter_core_session(session: u64) { bridge::set_core_session(session); }

/// Java content-area resize callback entry point (non-blocking, session-bound).
pub fn handle_content_resized(session: u64, width: i32, height: i32) {
    bridge::handle_content_resized(session, width, height);
}

/// General Java widget-event callback entry point (non-blocking, session-bound).
/// `code` is the stable event-kind ABI shared with `AndroidHost.java`.
#[allow(clippy::too_many_arguments)]
pub fn handle_event(session: u64, handle: u64, code: i32, int_arg: i32, long_arg: i64, double_arg: f64,
    text: Option<String>) {
    bridge::handle_event(session, handle, code, int_arg, long_arg, double_arg, text);
}

/// Variant used by the bundled harness that reuses the nativeOnEvent JNIEnv
/// instead of re-attaching/re-fetching it on every UI event.
#[allow(clippy::too_many_arguments)]
pub fn handle_event_with_env(env: &mut jni::JNIEnv<'_>, session: u64, handle: u64, code: i32, int_arg: i32,
    long_arg: i64, double_arg: f64, text: Option<String>) {
    bridge::handle_event_with_env(env, session, handle, code, int_arg, long_arg, double_arg, text);
}

/// Ask the matching Android backend session to stop (snapshot completion /
/// Activity teardown). Safe to call from any thread; stale sessions are ignored.
pub fn request_quit(session: u64) { bridge::request_quit_from_java(session); }

/// Clean up a host session when its core thread exits (normal return or caught
/// panic), scheduling idempotent Java host teardown/finish and releasing the
/// runtime/GlobalRef.
pub fn session_finished(session: u64) { bridge::finish_session(session); }

/// Log a diagnostic line with the shared `rsfusion` logcat tag.
pub fn log_info(message: &str) { support::log_info(message); }

/// Log an error line with the shared `rsfusion` logcat tag.
pub fn log_error(message: &str) { support::log_error(message); }

/// Launch the platform's Android backend for an example's view.
pub fn run<V: crate::runner::IntoView + 'static>(view: V) { crate::runner::run_with(view, AndroidBackend::new()); }

/// Open a URL through an Android VIEW intent (called from `rsfusion::open_url`).
pub fn open_url(url: &str) {
    if let Some(host) = bridge::current_core_host() {
        let url = url.to_string();
        let _ = host.post_ui(move |env, host| {
            android_api::open_url(env, host, &url);
            Ok(())
        });
    } else {
        support::log_warn(&format!("open_url({url}) called without a bound Android host session"));
    }
}

/// One native window: the main Activity content or a modal Dialog window.
struct WindowState {
    is_dialog: bool, on_screen: bool,
    /// Declared/natural content size in dp (dialog Geometry before show).
    desired_dp: (i32, i32),
    /// Actual dialog content size reported by Java, in pixels.
    content_px: Option<(i32, i32)>,
}

/// One running `exec_modal` loop. Nested dialogs push onto this stack.
struct ModalState { window: EltId, done: bool, accepted: bool, }

pub struct AndroidBackend {
    host: Option<Arc<bridge::HostRuntime>>, session: u64, shared: Arc<bridge::SharedState>, density: f32,
    theme: crate::theme::Theme, event_handler: Option<Box<dyn FnMut(&mut AndroidBackend, EltId, Event)>>,
    /// Backend-assigned ids handed to Java. Using a fresh handle per node avoids
    /// colliding node numbers between the main tree and dialog trees, and keeps
    /// Java callbacks from ever carrying a Rust pointer.
    id_to_handle: HashMap<EltId, u64>, handle_to_id: HashMap<u64, EltId>, kinds: HashMap<EltId, WidgetKind>,
    widget_parents: HashMap<EltId, Option<EltId>>, widget_children: HashMap<EltId, Vec<EltId>>,
    widget_visible: HashMap<EltId, bool>, widget_enabled: HashMap<EltId, bool>,
    scroll_bar_horizontal: HashMap<EltId, bool>, scroll_bars: HashMap<EltId, widgets::scroll_bar::State>,
    group_boxes: HashMap<EltId, widgets::group_box::State>,
    pub(in crate::ports::android) tables: HashMap<EltId, widgets::table::State>,
    pub(in crate::ports::android) trees: HashMap<EltId, widgets::tree::State>,
    pub(in crate::ports::android) tab_bars: HashMap<EltId, widgets::tabs::State>,
    pub(in crate::ports::android) splitters: HashMap<EltId, widgets::splitter::State>,
    widget_states: HashMap<EltId, widgets::state::State>,
    pub(in crate::ports::android) dirty_grids: std::collections::HashSet<EltId>, next_handle: u64,
    root_id: Option<EltId>, pending_outbound: Vec<OutboundUpdate>, snapshot: bool, windows: HashMap<EltId, WindowState>,
    window_stack: Vec<EltId>, window_of: HashMap<EltId, EltId>, modals: Vec<ModalState>, main_window: Option<EltId>,
    next_dialog_request: u64, next_progress_dialog_id: u64,
    widget_shortcuts: HashMap<EltId, Vec<crate::shortcut::Shortcut>>,
    window_shortcuts: HashMap<EltId, (EltId, Vec<crate::shortcut::Shortcut>)>, quitting: bool,
}

impl AndroidBackend {
    fn empty() -> Self {
        Self {
            host: None, session: 0, shared: Arc::default(), density: 0.0, theme: Default::default(),
            event_handler: None, id_to_handle: HashMap::new(), handle_to_id: HashMap::new(), kinds: HashMap::new(),
            widget_parents: HashMap::new(), widget_children: HashMap::new(), widget_visible: HashMap::new(),
            widget_enabled: HashMap::new(), scroll_bar_horizontal: HashMap::new(), scroll_bars: HashMap::new(),
            group_boxes: HashMap::new(), tables: HashMap::new(), trees: HashMap::new(), tab_bars: HashMap::new(),
            splitters: HashMap::new(), widget_states: HashMap::new(), dirty_grids: std::collections::HashSet::new(),
            next_handle: 1, root_id: None, pending_outbound: Vec::new(), snapshot: false, windows: HashMap::new(),
            window_stack: Vec::new(), window_of: HashMap::new(), modals: Vec::new(), main_window: None,
            next_dialog_request: 1, next_progress_dialog_id: 1, widget_shortcuts: HashMap::new(),
            window_shortcuts: HashMap::new(), quitting: false,
        }
    }

    pub fn new() -> Self {
        let session = bridge::current_core_session();
        let host = bridge::runtime_for_session(session);
        // Capture the runtime and density once for the lifetime of this backend;
        // subsequent JNI calls use this bound host, never a global lookup.
        let (shared, density, theme, snapshot) = match host.as_ref() {
            Some(host) => (Arc::clone(&host.shared), host.density, host.theme.clone(), host.snapshot), None => {
                support::log_error(&format!(
                    "AndroidBackend::new called without a bound host session (session {session})"));
                (Arc::new(bridge::SharedState::new(None)), 1.0, crate::theme::Theme::light(), false)
            }
        };
        let mut backend = Self::empty();
        backend.host = host;
        backend.session = session;
        backend.shared = shared;
        backend.density = density;
        backend.theme = theme;
        backend.snapshot = snapshot;
        backend
    }

    pub(super) fn density(&self) -> f32 { self.density }

    pub(super) fn theme_snapshot(&self) -> &crate::theme::Theme { &self.theme }

    pub(in crate::ports::android) fn scroll_bar_state(&mut self, id: EltId) -> &mut widgets::scroll_bar::State {
        self.scroll_bars.entry(id).or_default()
    }

    pub(in crate::ports::android) fn group_box_state(&mut self, id: EltId) -> &mut widgets::group_box::State {
        self.group_boxes.entry(id).or_default()
    }

    pub(in crate::ports::android) fn host(&self) -> Option<&bridge::HostRuntime> { self.host.as_deref() }

    pub(in crate::ports::android) fn ui_font(&self) -> crate::canvas::FontSpec { self.theme.ui_font.clone() }

    pub(super) fn scroll_bar_horizontal(&self, id: EltId) -> bool {
        self.scroll_bar_horizontal.get(&id).copied().unwrap_or(false)
    }

    pub(super) fn set_scroll_bar_horizontal(&mut self, id: EltId, horizontal: bool) {
        self.scroll_bar_horizontal.insert(id, horizontal);
    }

    pub(super) fn snapshot_mode(&self) -> bool { self.snapshot }

    pub(super) fn can_show_services_dialog(&self) -> bool {
        !self.snapshot && !self.quitting && !self.shared.is_quit_requested()
    }

    pub(super) fn next_dialog_request_id(&mut self) -> u64 {
        let id = self.next_dialog_request;
        self.next_dialog_request = id.wrapping_add(1).max(1);
        id
    }

    pub(super) fn next_progress_dialog_id(&mut self) -> u64 {
        let id = self.next_progress_dialog_id;
        self.next_progress_dialog_id = id.wrapping_add(1).max(1);
        id
    }

    fn window_resized(&mut self, id: EltId, width_px: i32, height_px: i32) {
        guard_if!(width_px <= 0 || height_px <= 0);
        let changed = {
            guard_some!(entry = self.windows.get_mut(&id));
            let changed = entry.content_px != Some((width_px, height_px));
            entry.content_px = Some((width_px, height_px));
            changed && entry.on_screen && self.window_stack.last() == Some(&id)
        };
        when!(changed, self.fire_event(id, Event::Resized););
    }

    fn window_cancelled(&mut self, id: EltId) {
        if let Some(modal) = self.modals.iter_mut().rev().find(|modal| modal.window == id && !modal.done)
        {
            modal.done = true;
            modal.accepted = false;
        }
    }

    fn push_widget_shortcuts(&self, id: EltId) {
        guard_some!(host = self.host.as_ref());
        guard_some!(handle = self.id_to_handle.get(&id).copied());
        let empty: Vec<crate::shortcut::Shortcut> = Vec::new();
        let shortcuts = self.widget_shortcuts.get(&id).unwrap_or(&empty);
        let bindings: Vec<bridge::ShortcutBinding> = shortcuts.iter().filter_map(|shortcut| {
            shortcut.action.as_ref().map(|action| bridge::ShortcutBinding {
                key: chrome::key_wire(shortcut.key), mods: chrome::mods_bits(shortcut.mods), target: handle,
                action: action.clone(), menu_action: false,
            })
        }).collect();
        store_shortcuts(host, handle, bindings, |state| &mut state.widget);
    }

    fn push_window_shortcuts(&self, window: EltId) {
        guard_some!(host = self.host.as_ref());
        guard_some!(window_handle = self.id_to_handle.get(&window).copied());
        let empty: Vec<crate::shortcut::Shortcut> = Vec::new();
        let (root, shortcuts) = match self.window_shortcuts.get(&window) {
            Some((root, shortcuts)) => (*root, shortcuts.as_slice()), None => (window, empty.as_slice()),
        };
        let root_handle = self.id_to_handle.get(&root).copied().unwrap_or(window_handle);
        let bindings: Vec<bridge::ShortcutBinding> = shortcuts.iter().map(|shortcut| bridge::ShortcutBinding {
            key: chrome::key_wire(shortcut.key), mods: chrome::mods_bits(shortcut.mods), target: root_handle,
            action: shortcut.action.clone().unwrap_or_default(), menu_action: false,
        }).collect();
        store_shortcuts(host, window_handle, bindings, |state| &mut state.window);
    }

    fn set_toolbar_shortcuts(&self, window_handle: u64, root_handle: u64, shortcuts: &[chrome::ToolbarShortcut]) {
        guard_some!(host = self.host.as_ref());
        let bindings: Vec<bridge::ShortcutBinding> = shortcuts.iter().map(|shortcut| bridge::ShortcutBinding {
            key: chrome::key_wire(shortcut.key), mods: chrome::mods_bits(shortcut.mods), target: root_handle,
            action: shortcut.action.clone(), menu_action: true,
        }).collect();
        store_shortcuts(host, window_handle, bindings, |state| &mut state.toolbar);
    }

    fn create_widget(&mut self, id: EltId, parent: Option<EltId>, kind: WidgetKind) {
        let handle = self.next_handle;
        self.next_handle = self.next_handle.saturating_add(1);
        self.id_to_handle.insert(id, handle);
        self.handle_to_id.insert(handle, id);
        self.kinds.insert(id, kind);
        let is_window = kind == WidgetKind::Window;
        if is_window {
            let is_dialog = self.main_window.is_some();
            when!(!is_dialog, self.main_window = Some(id););
            self.windows.insert(id, WindowState {
                    is_dialog, on_screen: false, desired_dp: (320, 200), content_px: None,
                });
            self.window_stack.push(id);
            self.window_of.insert(id, id);
        }
        // Root nodes have no parent (usually Window, but a non-Window root is
        // valid too); Tick/Resized must target whichever node is the root.
        when!(self.root_id.is_none() && parent.is_none(), self.root_id = Some(id););
        self.widget_parents.insert(id, parent);
        self.widget_visible.insert(id, true);
        self.widget_enabled.insert(id, true);
        if_some!(parent = parent, self.widget_children.entry(parent).or_default().push(id););
        let window_id = if is_window {
            id
        } else {
            parent.and_then(|parent| self.window_of.get(&parent).copied()).or_else(|| self.window_stack.last().copied())
                .unwrap_or(id)
        };
        when!(!is_window, self.window_of.insert(id, window_id););
        widgets::create(self, id, kind, handle, parent, window_id);
        let visible = self.effective_visible(id);
        let enabled = self.effective_enabled(id);
        when!(!visible, self.apply_widget_visibility(id););
        when!(!enabled, self.apply_widget_enabled(id););
    }

    /// Remove backend bookkeeping for a destroyed node and return the Java
    /// handle to destroy. Consecutive destroys are batched into one UI-thread
    /// call by `push_updates`, so closing a dialog does not pay one blocking
    /// JNI roundtrip per widget.
    fn detach_widget(&mut self, id: EltId) -> Option<u64> {
        let was_window = self.kinds.get(&id) == Some(&WidgetKind::Window);
        let handle_before = self.id_to_handle.get(&id).copied();
        let widget_shortcut_removed = self.widget_shortcuts.remove(&id).is_some();
        if widget_shortcut_removed {
            if let (Some(host), Some(handle)) = (self.host.as_ref(), handle_before) {
                support::lock_or_recover!(host.ui_state.shortcuts).widget.remove(&handle);
            }
        }
        let mut window_focus_restore = None;
        if was_window {
            let was_main = self.main_window == Some(id);
            let previous_handle = self.window_stack.iter().rev().find(|&&entry| entry != id).copied()
                .or_else(|| self.main_window.filter(|&entry| entry != id))
                .and_then(|entry| self.id_to_handle.get(&entry).copied());
            if_some!(handle = handle_before,
                window_focus_restore = Some((handle, previous_handle.unwrap_or(0), was_main)););
            self.window_shortcuts.remove(&id);
            if let (Some(host), Some(handle)) = (self.host.as_ref(), handle_before) {
                let mut shortcuts = support::lock_or_recover!(host.ui_state.shortcuts);
                shortcuts.window.remove(&handle);
                shortcuts.toolbar.remove(&handle);
            }
            if self.main_window == Some(id) {
                if_some!(host = self.host.as_ref(), widgets::toolbar::remove(host););
            }
            if let Some(modal) = self.modals.iter_mut().rev().find(|modal| modal.window == id && !modal.done)
            {
                modal.done = true;
                modal.accepted = false;
            }
            self.windows.remove(&id);
            self.window_stack.retain(|&entry| entry != id);
            self.window_of.remove(&id);
            when!(self.main_window == Some(id), self.main_window = self.window_stack.first().copied(););
        }
        if_some!(kind = self.kinds.get(&id).copied(), widgets::destroy(self, id, kind););
        self.dirty_grids.remove(&id);
        self.kinds.remove(&id);
        self.scroll_bar_horizontal.remove(&id);
        self.scroll_bars.remove(&id);
        self.group_boxes.remove(&id);
        self.unregister_widget(id);
        let handle = self.id_to_handle.remove(&id);
        if let Some(handle) = handle {
            self.handle_to_id.remove(&handle);
            if_some!(host = self.host.as_ref(), host.invalidate_measure(handle););
        }
        self.window_of.remove(&id);
        when!(self.root_id == Some(id), self.root_id = self.window_stack.first().copied(););
        if let Some((window_handle, previous_handle, was_main)) = window_focus_restore {
            if_some!(host = self.host.clone(),
                bridge::focus_after_window_destroyed(&host, window_handle, previous_handle, was_main););
        }
        if widget_shortcut_removed || was_window {
            if_some!(host = self.host.as_ref(), bridge::sync_shortcuts_active(host););
        }
        handle
    }

    fn unregister_widget(&mut self, id: EltId) {
        if let Some(Some(parent)) = self.widget_parents.remove(&id) {
            if_some!(children = self.widget_children.get_mut(&parent), children.retain(|&child| child != id););
        }
        if let Some(children) = self.widget_children.remove(&id) {
            for child in children {
                if_some!(parent = self.widget_parents.get_mut(&child), *parent = None;);
            }
        }
        self.widget_visible.remove(&id);
        self.widget_enabled.remove(&id);
    }

    fn ancestors_all(map: &HashMap<EltId, bool>, parents: &HashMap<EltId, Option<EltId>>, id: EltId) -> bool {
        let mut current = Some(id);
        while let Some(node) = current {
            guard_if!(!map.get(&node).copied().unwrap_or(true), false);
            current = parents.get(&node).copied().flatten();
        }
        true
    }

    fn effective_visible(&self, id: EltId) -> bool {
        Self::ancestors_all(&self.widget_visible, &self.widget_parents, id)
    }

    fn apply_widget_visibility(&mut self, root: EltId) {
        let ancestor_visible = self.widget_parents.get(&root).copied().flatten()
            .is_none_or(|parent| self.effective_visible(parent));
        let mut stack = vec![(root, ancestor_visible)];
        guard_some!(host = self.host.clone());
        while let Some((id, ancestors_visible)) = stack.pop() {
            let own_visible = self.widget_visible.get(&id).copied().unwrap_or(true);
            let visible = ancestors_visible && own_visible;
            if widgets::splitter::is_direct_pane(self, id) {
                widgets::splitter::set_pane_visible_for(self, id, visible);
            } else if let Some(handle) = self.id_to_handle.get(&id).copied() {
                let _ = host.post_ui(move |env, host| {
                    if let Some(view) = host.view_ref(handle) {
                        android_api::set_visibility(env, &view, if visible { android_api::VIEW_VISIBLE } else {
                            android_api::VIEW_INVISIBLE
                        })?;
                    }
                    Ok(())
                });
            }
            if let Some(children) = self.widget_children.get(&id) {
                children.iter().rev().into_iter().for_each(|&child| { stack.push((child, visible)); });
            }
        }
    }

    fn set_widget_visible(&mut self, id: EltId, visible: bool) {
        self.widget_visible.insert(id, visible);
        self.apply_widget_visibility(id);
    }

    fn effective_enabled(&self, id: EltId) -> bool {
        Self::ancestors_all(&self.widget_enabled, &self.widget_parents, id)
    }

    fn apply_widget_enabled(&mut self, root: EltId) {
        let ancestor_enabled = self.widget_parents.get(&root).copied().flatten()
            .is_none_or(|parent| self.effective_enabled(parent));
        let mut stack = vec![(root, ancestor_enabled)];
        guard_some!(host = self.host.clone());
        while let Some((id, ancestors_enabled)) = stack.pop() {
            let own_enabled = self.widget_enabled.get(&id).copied().unwrap_or(true);
            let enabled = ancestors_enabled && own_enabled;
            if let Some(handle) = self.id_to_handle.get(&id).copied() {
                let kind = self.kinds.get(&id).copied();
                let _ = host.post_ui(move |env, host| {
                    if_some!(view = host.view_ref(handle), android_api::set_enabled_recursive(env, &view, enabled)?;);
                    Ok(())
                });
                match kind {
                    Some(WidgetKind::Table) => {
                        widgets::table::set_enabled(self, id, enabled);
                    }
                    Some(WidgetKind::Tree) => {
                        widgets::tree::set_enabled(self, id, enabled);
                    }
                    Some(WidgetKind::TabBar) => {
                        widgets::tabs::set_enabled(self, id, enabled);
                    }
                    Some(WidgetKind::Splitter) => {
                        widgets::splitter::set_enabled(self, id, enabled);
                    }
                    Some(WidgetKind::ScrollBar) => {
                        if_some!(handle = self.id_to_handle.get(&id).copied(),
                            widgets::scroll_bar::set_enabled(self, id, handle, enabled););
                    }
                    _ => {}
                }
            }
            if let Some(children) = self.widget_children.get(&id) {
                children.iter().rev().into_iter().for_each(|&child| { stack.push((child, enabled)); });
            }
        }
    }

    fn set_widget_enabled(&mut self, id: EltId, enabled: bool) {
        self.widget_enabled.insert(id, enabled);
        self.apply_widget_enabled(id);
    }

    fn apply_prop(&mut self, id: EltId, prop: PropKind, value: PropValue) {
        guard_some!(kind = self.kinds.get(&id).copied());
        guard_some!(handle = self.id_to_handle.get(&id).copied());
        let text_content_edit = prop == PropKind::Text && matches!(kind,
                WidgetKind::TextField | WidgetKind::TextArea | WidgetKind::RichTextArea);
        if !text_content_edit && !matches!(prop, PropKind::Geometry | PropKind::Visible | PropKind::Enabled
                    | PropKind::FgColor| PropKind::BgColor| PropKind::Focus| PropKind::Tooltip)
        {
            if_some!(host = self.host.as_ref(), host.invalidate_measure(handle););
        }
        if let (PropKind::Visible, PropValue::Bool(visible)) = (&prop, &value) {
            self.set_widget_visible(id, *visible);
            return;
        }
        if let (PropKind::Enabled, PropValue::Bool(enabled)) = (&prop, &value) {
            self.set_widget_enabled(id, *enabled);
            return;
        }
        if kind == WidgetKind::Window {
            if let (PropKind::Geometry, PropValue::Rect(rect)) = (&prop, &value) {
                if_some!(entry = self.windows.get_mut(&id),
                    entry.desired_dp = (rect.width.max(0), rect.height.max(0)););
            }
        }
        guard_if!(widgets::apply(self, id, handle, kind, prop, &value));
        // Widget properties not handled by `widgets::apply` are accepted as
        // no-ops so new props do not require bridge or runner changes; core
        // geometry/visibility/enabled fallthroughs are still reported below.
        when!(matches!(prop, PropKind::Geometry | PropKind::Visible | PropKind::Enabled),
            support::log_warn(&format!("unhandled core prop {prop:?} for {kind:?} handle {handle}")););
    }

    pub(in crate::ports::android) fn fire_event(&mut self, id: EltId, event: Event) {
        let kind = self.kinds.get(&id).copied();
        let invalidates = match event {
            Event::TextChanged(_) => !matches!(kind,
                Some(WidgetKind::TextField | WidgetKind::TextArea | WidgetKind::RichTextArea)),
            Event::SelectionChanged(_)| Event::CheckToggled(_)| Event::ValueChanged(_)| Event::ValueChangedFloat(_)
            | Event::TabChanged(_) => true, _ => false,
        };
        if invalidates {
            if let (Some(host), Some(handle)) = (self.host.as_ref(), self.id_to_handle.get(&id).copied())
            {
                host.invalidate_measure(handle);
            }
        }
        guard_some!(handler = self.event_handler.as_mut());
        let handler_ptr: *mut Box<dyn FnMut(&mut AndroidBackend, EltId, Event)> = handler;
        let result = crate::panic_guard::catch_handler(|| {
            // SAFETY: `handler` lives in `self.event_handler` for the duration
            // of the call and is not moved or replaced here. The runner's
            // event dispatch is re-entrant by contract; the backend keeps no
            // ordinary references across the call.
            unsafe { (*handler_ptr)(self, id, event) };
        });
        if_err!(message = result,
            support::log_error(&format!("panic caught in Android event handler (id {id:?}): {message}")););
    }

    /// Resolve a Java widget handle only when it belongs to the window whose
    /// tree is currently active (the top window on `window_stack`). Events from
    /// an underlying main/outer window that were queued just before a modal
    /// dialog opened must not be dispatched into the dialog tree, where the
    /// same arena index would name a different node.
    fn active_event_target(&self, handle: u64) -> Option<EltId> {
        let id = self.handle_to_id.get(&handle).copied()?;
        let top = self.window_stack.last().copied()?;
        (self.window_of.get(&id).copied() == Some(top)).then_some(id)
    }

    fn fire_root(&mut self, event: Event) {
        if_some!(root = self.window_stack.last().copied().or(self.root_id), self.fire_event(root, event););
    }

    /// Dispatch one batch of queued native events. Shared by the main event
    /// loop and `exec_modal`, which pumps events while waiting for a dialog
    /// response without duplicating the main loop.
    fn fire_value_event(&mut self, id: EltId, event: NativeEvent) {
        match event {
            NativeEvent::ValueChanged(_, value) => self.fire_event(id, Event::ValueChanged(value)),
            NativeEvent::ValueChangedFloat(_, value) => {
                self.fire_event(id, Event::ValueChangedFloat(value));
            }
            _ => {}
        }
    }

    fn fire_active_event(&mut self, handle: u64, event: Event) {
        if_some!(id = self.active_event_target(handle), self.fire_event(id, event););
    }

    fn pump_batch(&mut self, batch: bridge::EventBatch) {
        if batch.quit {
            self.quitting = true;
            return;
        }
        when!(batch.tick, self.fire_root(Event::Tick););
        macro_rules! grid_dispatch {
            ($handle:expr, $active:expr, $method:ident $(, $arg:expr)*) => {{
                let id = if $active { self.active_event_target($handle) } else {
                    self.handle_to_id.get(&$handle).copied()
                };
                if let Some(id) = id {
                    match self.kinds.get(&id).copied() {
                        Some(WidgetKind::Table) => widgets::table::$method(self, id $(, $arg)*),
                        Some(WidgetKind::Tree) => widgets::tree::$method(self, id $(, $arg)*), _ => {}
                    }
                }
            }};
        }
        for event in batch.events {
            guard_if!(self.quitting, break);
            match event {
                NativeEvent::Click(handle) => {
                    if let Some(id) = self.active_event_target(handle) {
                        if matches!(self.kinds.get(&id), Some(WidgetKind::DatePicker | WidgetKind::TimePicker)) {
                            widgets::native::open_picker_dialog(self, id, handle);
                        } else {
                            self.fire_event(id, Event::Clicked);
                        }
                    }
                }
                NativeEvent::TextChanged(handle, text) => {
                    let Some(id) = self.active_event_target(handle) else { continue };
                    let kind = self.kinds.get(&id).copied();
                    if matches!(kind, Some(WidgetKind::TextField | WidgetKind::TextArea | WidgetKind::RichTextArea)) {
                        let duplicate = self.widget_states.get(&id).is_some_and(|state| state.last_text == text);
                        if !duplicate {
                            if_some!(state = self.widget_states.get_mut(&id), state.last_text = text.clone(););
                            self.fire_event(id, Event::TextChanged(text));
                        }
                        continue;
                    }
                    if kind == Some(WidgetKind::DatePicker) {
                        if let Some((y, m, d)) = widgets::native::parse_date_text(&text) {
                            if let Some(state) = self.widget_states.get_mut(&id) {
                                state.date_year = y;
                                state.date_month = m;
                                state.date_day = d;
                                state.last_text = text.clone();
                            }
                            self.fire_event(id, Event::TextChanged(text));
                        }
                        continue;
                    }
                    if kind == Some(WidgetKind::TimePicker) {
                        if let Some((h, m, s)) = widgets::native::parse_time_text(&text) {
                            if let Some(state) = self.widget_states.get_mut(&id) {
                                state.time_hour = h;
                                state.time_minute = m;
                                state.time_second = s;
                                state.last_text = text.clone();
                            }
                            self.fire_event(id, Event::TextChanged(text));
                        }
                        continue;
                    }
                    self.fire_event(id, Event::TextChanged(text));
                }
                NativeEvent::SelectionChanged(handle, selection) => {
                    let Some(id) = self.active_event_target(handle) else { continue };
                    if self.kinds.get(&id) == Some(&WidgetKind::ListBox) {
                        if self.effective_enabled(id) {
                            if_some!(state = self.widget_states.get_mut(&id),
                                state.list_selection = selection.clone(););
                            self.fire_event(id, Event::SelectionChanged(selection));
                        }
                    } else {
                        self.fire_event(id, Event::SelectionChanged(selection));
                    }
                }
                NativeEvent::CheckToggled(handle, checked) => {
                    let Some(id) = self.active_event_target(handle) else { continue };
                    let previous = self.widget_states.get(&id).map(|state| state.checked).unwrap_or(!checked);
                    if previous != checked {
                        if_some!(state = self.widget_states.get_mut(&id), state.checked = checked;);
                        self.fire_event(id, Event::CheckToggled(checked));
                    }
                }
                NativeEvent::ValueChanged(handle, value) => {
                    self.fire_active_event(handle, Event::ValueChanged(value));
                }
                NativeEvent::ValueChangedFloat(handle, value) => {
                    self.fire_active_event(handle, Event::ValueChangedFloat(value));
                }
                NativeEvent::SliderProgress(handle, progress, from_user) => {
                    let Some(id) = self.active_event_target(handle) else { continue };
                    if self.kinds.get(&id) == Some(&WidgetKind::Slider) && from_user {
                        let value = self.widget_states.get(&id).map(|state| {
                                state.slider_min.saturating_add(progress as i64).clamp(state.slider_min, state.slider_max)
                            }).unwrap_or(progress as i64);
                        if_some!(state = self.widget_states.get_mut(&id), state.slider_value = value;);
                        self.fire_event(id, Event::ValueChanged(value));
                    }
                }
                NativeEvent::ComboSelected(handle, position) => {
                    let Some(id) = self.active_event_target(handle) else { continue };
                    guard_if!(self.kinds.get(&id) != Some(&WidgetKind::ComboBox), continue);
                    let mut changed = None;
                    if let Some(state) = self.widget_states.get_mut(&id) {
                        if position < state.options.len() && state.combo_selection != position as i32 {
                            state.combo_selection = position as i32;
                            let text = state.options[position].clone();
                            state.combo_desired_text = text.clone();
                            state.last_text = text.clone();
                            changed = Some(text);
                        }
                    }
                    if_some!(text = changed, self.fire_event(id, Event::TextChanged(text)););
                }
                NativeEvent::SpinNudge(handle, delta) => {
                    if let Some(id) = self.active_event_target(handle) {
                        if matches!(self.kinds.get(&id), Some(WidgetKind::SpinBox | WidgetKind::DoubleSpinBox)) {
                            if_some!(event = widgets::native::handle_spin_nudge(self, id, handle, delta),
                                self.fire_value_event(id, event););
                        }
                    }
                }
                NativeEvent::EditorAction(handle, _action) => {
                    if let Some(id) = self.active_event_target(handle) {
                        if matches!(self.kinds.get(&id), Some(WidgetKind::SpinBox | WidgetKind::DoubleSpinBox)) {
                            if_some!(event = widgets::native::commit_spin_field(self, id, handle, true),
                                self.fire_value_event(id, event););
                        }
                    }
                }
                NativeEvent::FocusChanged(handle, has_focus) => {
                    if let Some(id) = self.active_event_target(handle) {
                        match self.kinds.get(&id).copied() {
                            Some(WidgetKind::SpinBox | WidgetKind::DoubleSpinBox) if !has_focus => {
                                if_some!(event = widgets::native::commit_spin_field(self, id, handle, false),
                                    self.fire_value_event(id, event););
                            }
                            Some(WidgetKind::TextField) if has_focus => {
                                widgets::native::apply_focus_selection(self, id, handle);
                            }
                            _ => {}
                        }
                    }
                }
                NativeEvent::GridScroll(handle, x, y, h, v) => {
                    grid_dispatch!(handle, true, handle_scroll, x, y, h, v);
                }
                NativeEvent::GridAccessibility(handle, virtual_id, action) => {
                    grid_dispatch!(handle, true, handle_accessibility_action, virtual_id, action);
                }
                NativeEvent::Touch(handle, action, x, y, time_ms) => {
                    let Some(id) = self.active_event_target(handle) else { continue };
                    match self.kinds.get(&id).copied() {
                        Some(WidgetKind::Splitter) => widgets::splitter::handle_touch(self, id, action, x, y),
                        Some(WidgetKind::Table) => widgets::table::handle_touch(self, id, action, x, y, time_ms),
                        Some(WidgetKind::Tree) => widgets::tree::handle_touch(self, id, action, x, y, time_ms), _ => {}
                    }
                }
                NativeEvent::TabChanged(handle, tab) => {
                    let Some(id) = self.active_event_target(handle) else { continue };
                    if self.kinds.get(&id) == Some(&WidgetKind::TabBar) {
                        if_some!(index = widgets::tabs::user_select(self, id, tab),
                            self.fire_event(id, Event::TabChanged(index)););
                    } else {
                        self.fire_event(id, Event::TabChanged(tab));
                    }
                }
                NativeEvent::RowClicked(handle, row) => self.fire_active_event(handle, Event::RowClicked(row)),
                NativeEvent::RowDoubleClicked(handle, row) => {
                    self.fire_active_event(handle, Event::RowDoubleClicked(row));
                }
                NativeEvent::RowRightClicked(handle, row) => {
                    self.fire_active_event(handle, Event::RowRightClicked(row));
                }
                NativeEvent::HeaderClicked(handle, column) => {
                    self.fire_active_event(handle, Event::HeaderClicked(column));
                }
                NativeEvent::ContextMenuRequest(handle, row, x, y) => {
                    self.fire_active_event(handle, Event::ContextMenuRequest { row, x, y });
                }
                NativeEvent::Input(handle, input) => {
                    let Some(id) = self.active_event_target(handle) else { continue };
                    match self.kinds.get(&id).copied() {
                        Some(WidgetKind::ScrollBar) => {
                            if_some!(value = widgets::scroll_bar::handle_input(self, id, handle, &input),
                                self.fire_event(id, Event::ValueChanged(value)););
                        }
                        Some(WidgetKind::SelfDrawn) => self.fire_event(id, Event::Input(input)), _ => {}
                    }
                }
                NativeEvent::CanvasFrameRejected(handle, cache_miss) => {
                    grid_dispatch!(handle, false, on_frame_rejected, cache_miss);
                }
                NativeEvent::CanvasFrameDrawn(handle) => {
                    grid_dispatch!(handle, false, on_frame_drawn);
                }
                NativeEvent::GridRetry(handle) => {
                    grid_dispatch!(handle, false, retry_redraw);
                }
                NativeEvent::WindowCancelled(handle) => {
                    if_some!(id = self.handle_to_id.get(&handle).copied(), self.window_cancelled(id););
                }
                NativeEvent::WindowResized(handle, width_px, height_px) => {
                    if_some!(id = self.handle_to_id.get(&handle).copied(),
                        self.window_resized(id, width_px, height_px););
                }
                NativeEvent::ShortcutTriggered(handle, menu_action, action) => {
                    let Some(id) = self.active_event_target(handle) else { continue };
                    if menu_action {
                        self.fire_event(id, Event::MenuAction(action));
                    } else {
                        self.fire_event(id, Event::Shortcut(action));
                    }
                }
                NativeEvent::OpenUrl(url) => crate::open_url(&url), NativeEvent::Resize => {
                    if let Some(main) = self.main_window {
                        when!(self.window_stack.last() == Some(&main), self.fire_event(main, Event::Resized););
                    }
                }
                NativeEvent::AccessibilityStateChanged(enabled) => {
                    let tables: Vec<EltId> = self.tables.keys().copied().collect();
                    let trees: Vec<EltId> = self.trees.keys().copied().collect();
                    for id in tables {
                        if enabled {
                            widgets::table::refresh_accessibility(self, id);
                        } else {
                            widgets::table::clear_accessibility(self, id);
                        }
                    }
                    for id in trees {
                        if enabled {
                            widgets::tree::refresh_accessibility(self, id);
                        } else {
                            widgets::tree::clear_accessibility(self, id);
                        }
                    }
                }
            }
        }
        self.flush_dirty_grids();
    }

    fn flush_dirty_grids(&mut self) {
        guard_if!(self.dirty_grids.is_empty());
        let ids: Vec<EltId> = self.dirty_grids.drain().collect();
        for id in ids {
            if self.tables.contains_key(&id) {
                widgets::table::flush_repaint(self, id);
            } else if self.trees.contains_key(&id) {
                widgets::tree::flush_repaint(self, id);
            }
        }
    }
}

impl Default for AndroidBackend {
    fn default() -> Self { Self::new() }
}

impl Drop for AndroidBackend {
    fn drop(&mut self) {
        self.shared.mark_finished();
        if let Some(host) = self.host.take() {
            // Tell Java to tear down its views and finish the Activity. This is
            // a posted/idempotent call, so it is safe from the Rust core thread
            // and still lets any snapshot capture complete first.
            if_err!(err = host.finish_host(),
                support::log_warn(&format!("finishHost during Android teardown failed: {err}")););
            bridge::remove_session(host.session);
            // `host` (and its JNI GlobalRef) drops here on the attached core
            // thread.
            drop(host);
        } else {
            bridge::remove_session(self.session);
        }
    }
}

macro_rules! delegate_dialogs {
    ($(fn $name:ident($($arg:ident: $ty:ty),*) $(-> $ret:ty)? = $path:path;)*) => {
        $(fn $name(&mut self, $($arg: $ty),*) $(-> $ret)? { $path(self, $($arg),*) })*
    };
}

fn store_shortcuts(host: &bridge::HostRuntime, key: u64, bindings: Vec<bridge::ShortcutBinding>,
    slot: fn(&mut runtime::ShortcutState) -> &mut HashMap<u64, Vec<bridge::ShortcutBinding>>) {
    let mut state = support::lock_or_recover!(host.ui_state.shortcuts);
    let map = slot(&mut state);
    if bindings.is_empty() {
        map.remove(&key);
    } else {
        map.insert(key, bindings);
    }
    drop(state);
    bridge::sync_shortcuts_active(host);
}

impl Services for AndroidBackend {
    fn push_updates(&mut self, updates: Vec<InboundUpdate>) {
        let mut updates = updates.into_iter().peekable();
        while let Some(update) = updates.next() {
            match update {
                InboundUpdate::Create { id, parent, kind } => {
                    self.create_widget(id, parent, kind);
                }
                InboundUpdate::Destroy { id } => {
                    let mut handles = Vec::new();
                    if_some!(handle = self.detach_widget(id), handles.push(handle););
                    while matches!(updates.peek(), Some(InboundUpdate::Destroy { .. })) {
                        if let Some(InboundUpdate::Destroy { id }) = updates.next() {
                            if_some!(handle = self.detach_widget(id), handles.push(handle););
                        }
                    }
                    if let Some(host) = self.host.as_ref() {
                        if_err!(err = host.destroy_views(&handles),
                            support::log_error(&format!("destroyViews failed: {err}")););
                    }
                }
                InboundUpdate::SetProp {
                    id, prop: (kind, value),
                } => self.apply_prop(id, kind, value), InboundUpdate::SetCell {
                    table, child, row, column,
                } => {
                    if let Some(host) = self.host.as_ref() {
                        let table_handle = self.id_to_handle.get(&table).copied();
                        let child_handle = self.id_to_handle.get(&child).copied();
                        if let (Some(table_handle), Some(child_handle)) = (table_handle, child_handle)
                        {
                            let _ = host;
                            let row = row.min(i32::MAX as usize) as i32;
                            let column = column.min(i32::MAX as usize) as i32;
                            widgets::table::set_cell(self, table, child, table_handle, child_handle, row, column);
                        }
                    }
                }
                InboundUpdate::SetShortcuts { id, shortcuts } => {
                    if shortcuts.is_empty() {
                        self.widget_shortcuts.remove(&id);
                    } else {
                        self.widget_shortcuts.insert(id, shortcuts);
                    }
                    self.push_widget_shortcuts(id);
                }
            }
        }
    }

    fn pull_updates(&mut self) -> Vec<OutboundUpdate> { std::mem::take(&mut self.pending_outbound) }

    fn process_events(&mut self) {}

    fn query(&self, id: EltId, what: QueryKind) -> (i32, i32) {
        let kind = self.kinds.get(&id).copied();
        guard_some_ret!(handle = self.id_to_handle.get(&id).copied(), support::fallback_query(kind, what));
        if_some!(kind = kind, guard_if!(let Some(size) = widgets::query(self, id, kind, handle, what), size););
        match kind {
            Some(WidgetKind::Container | WidgetKind::Window | WidgetKind::Spacer) => (0, 0),
            Some(WidgetKind::HLine) => (0, 2), Some(WidgetKind::VLine) => (2, 0),
            _ => support::fallback_query(kind, what),
        }
    }

    delegate_dialogs! {
        fn msgbox(kind: MsgBoxKind, title: &str, msg: &str) = dialogs::msgbox;
        fn confirm(title: &str, msg: &str) -> bool = dialogs::confirm;
        fn open_file_dialog(title: &str, filter: &str) -> Option<PathBuf> = dialogs::open_file;
        fn save_file_dialog(title: &str, filter: &str) -> Option<PathBuf> = dialogs::save_file;
        fn pick_directory_dialog(title: &str) -> Option<PathBuf> = dialogs::pick_directory;
    }

    fn set_clipboard_text(&mut self, text: &str) {
        if let Some(host) = self.host.clone() {
            let text = text.to_string();
            let _ = host.post_ui(move |env, host| {
                android_api::set_clipboard_text(env, host, &text);
                Ok(())
            });
        }
    }

    fn get_clipboard_text(&mut self) -> Option<String> {
        let host = self.host.clone()?;
        host.call_ui(|env, host| Ok(android_api::get_clipboard_text(env, host))).ok().flatten()
    }

    delegate_dialogs! {
        fn show_context_menu(items: &[MenuItem]) -> Option<usize> = dialogs::show_context_menu;
        fn color_dialog(initial: Color) -> Option<Color> = dialogs::color_dialog;
        fn font_dialog(initial: Font) -> Option<Font> = dialogs::font_dialog;
        fn input_text(title: &str, label: &str, initial: &str, password: bool) -> Option<String> = dialogs::input_text;
        fn input_int(title: &str, label: &str, initial: i64, min: i64, max: i64, step: i64) -> Option<i64> = dialogs::input_int;
        fn input_double(title: &str, label: &str, initial: f64, min: f64, max: f64, decimals: i32) -> Option<f64> = dialogs::input_double;
        fn input_item(title: &str, label: &str, items: &[String], current: usize, editable: bool) -> Option<usize> = dialogs::input_item;
        fn progress_dialog_open(title: &str, label: &str, min: i64, max: i64, cancelable: bool) -> u64 = dialogs::progress_open;
        fn progress_dialog_set_value(id: u64, value: i64, label: &str) = dialogs::progress_set_value;
    }

    fn progress_dialog_cancelled(&self, id: u64) -> bool { dialogs::progress_cancelled(self, id) }

    fn progress_dialog_close(&mut self, id: u64) -> bool { dialogs::progress_close(self, id) }

    fn window_handle(&self) -> WindowHandle { WindowHandle(self as *const Self as usize) }

    fn style_name(&self) -> String { "android".to_string() }

    fn natural_button_size(&self, text: Option<&str>, _icon: Option<&str>, _icon_size: i32, flat: bool) -> (i32, i32) {
        if let Some(host) = self.host.clone() {
            let label = text.unwrap_or("").to_string();
            if let Ok((width_px, height_px)) = host.call_ui(move |env, host| {
                android_api::measure_button_px(env, host, &label, flat)
            }) {
                let width = support::px_to_dp_ceil(width_px as f64, self.density).max(1);
                let height = support::px_to_dp_ceil(height_px as f64, self.density).max(1);
                return (width, height);
            }
        }
        let chars = text.map(|text| text.chars().count()).unwrap_or(0) as i32;
        ((chars * 8 + 32).max(44), 48)
    }

    fn theme(&self) -> crate::theme::Theme { self.theme.clone() }

    fn theme_refresher(&self) -> Option<fn() -> crate::theme::Theme> { Some(bridge::current_theme) }

    fn text_metrics_resolver(&self) -> Option<crate::canvas::TextMetricsResolver> {
        Some((android_measure_text, android_font_metrics))
    }

    fn measure_text(&self, font: &FontSpec, text: &str) -> (i32, i32) { android_measure_text(font, text) }

    fn font_metrics(&self, font: &FontSpec) -> crate::canvas::FontMetrics { android_font_metrics(font) }

    fn prepare_window_content_size(&self, root: EltId, desired: (i32, i32)) -> Option<(i32, i32)> {
        let entry = self.windows.get(&root)?;
        guard_if!(!entry.is_dialog, None);
        let handle = self.id_to_handle.get(&root).copied()?;
        let host = self.host.as_ref()?;
        let width_px = support::dp_to_px(desired.0.max(1), self.density);
        let height_px = support::dp_to_px(desired.1.max(1), self.density);
        match host.set_dialog_requested_size(handle, width_px, height_px) {
            Ok((w_px, h_px)) if w_px > 0 && h_px > 0 => {
                let w = support::px_to_dp_floor(w_px as f64, self.density).max(1);
                let h = support::px_to_dp_floor(h_px as f64, self.density).max(1);
                Some((w, h))
            }
            Ok(_) => Some((desired.0.max(1), desired.1.max(1))), Err(err) => {
                support::log_warn(&format!("setDialogRequestedSize(handle {handle}) failed: {err}"));
                Some((desired.0.max(1), desired.1.max(1)))
            }
        }
    }

    fn content_size(&self) -> Option<(i32, i32)> {
        let top = *self.window_stack.last()?;
        let entry = self.windows.get(&top)?;
        guard_if!(!entry.on_screen, None);
        if entry.is_dialog {
            if let Some((width_px, height_px)) = entry.content_px {
                let width = support::px_to_dp_floor(width_px as f64, self.density);
                let height = support::px_to_dp_floor(height_px as f64, self.density);
                guard_if!(width > 0 && height > 0, Some((width, height)));
            }
            let (width, height) = entry.desired_dp;
            return (width > 0 && height > 0).then_some((width, height));
        }
        let (width_px, height_px) = self.shared.content_px()?;
        let width = support::px_to_dp_floor(width_px as f64, self.density);
        let height = support::px_to_dp_floor(height_px as f64, self.density);
        (width > 0 && height > 0).then_some((width, height))
    }

    fn wake(&self) { self.shared.request_tick(); }

    fn waker(&self) -> crate::mpsc::Waker {
        let shared = Arc::clone(&self.shared);
        crate::mpsc::Waker::new(move || shared.request_tick())
    }

    fn exec_modal(&mut self, id: EltId) -> bool {
        if self.snapshot {
            support::log_info("rsfusion: snapshot: exec_modal skipped");
            return false;
        }
        guard_if!(self.quitting || self.shared.is_quit_requested(), false);
        let Some(host) = self.host.clone() else {
            support::log_error("exec_modal skipped: no bound Android host runtime");
            return false;
        };
        guard_some!(handle = self.id_to_handle.get(&id).copied());
        guard_if!(!self.windows.get(&id).is_some_and(|entry| entry.is_dialog), false);
        if_some!(entry = self.windows.get_mut(&id), entry.on_screen = true;);
        match host.show_dialog(handle) {
            Ok((width_px, height_px)) if width_px > 0 && height_px > 0 => {
                if_some!(entry = self.windows.get_mut(&id), entry.content_px = Some((width_px, height_px)););
            }
            Ok(_) => {
                support::log_error(&format!("showDialog(handle {handle}) returned empty content"));
                if_some!(entry = self.windows.get_mut(&id), entry.on_screen = false;);
                return false;
            }
            Err(err) => {
                support::log_error(&format!("showDialog(handle {handle}) failed: {err}"));
                if_some!(entry = self.windows.get_mut(&id), entry.on_screen = false;);
                return false;
            }
        }
        self.modals.push(ModalState {
            window: id, done: false, accepted: false,
        });
        // The dialog's setup layout ran before it was on screen; notify once
        // against the now-real content size, and guarantee a Tick so worker
        // messages queued before exec_modal are drained inside the modal loop.
        self.fire_event(id, Event::Resized);
        self.shared.request_tick();
        let mut accepted = false;
        while !self.quitting && !self.shared.is_quit_requested() {
            let done = self.modals.iter().rev().find(|modal| modal.window == id).is_none_or(|modal| modal.done);
            guard_if!(done || !self.windows.contains_key(&id), break);
            let batch = self.shared.wait_batch();
            if batch.quit {
                self.quitting = true;
                break;
            }
            self.pump_batch(batch);
        }
        if_some!(position = self.modals.iter().rposition(|modal| modal.window == id),
            accepted = self.modals.remove(position).accepted;);
        if_some!(entry = self.windows.get_mut(&id), entry.on_screen = false;);
        if_err!(err = host.dismiss_dialog(handle),
            support::log_warn(&format!("dismissDialog(handle {handle}) failed: {err}")););
        // Re-post a wake after the modal unwinds so worker messages queued for
        // the restored main view are not stranded.
        self.shared.request_tick();
        accepted
    }

    fn end_modal(&mut self, accept: bool) {
        guard_some!(position = self.modals.iter().rposition(|modal| !modal.done));
        self.modals[position].done = true;
        self.modals[position].accepted = accept;
        let window = self.modals[position].window;
        if let (Some(host), Some(handle)) = (self.host.clone(), self.id_to_handle.get(&window).copied())
        {
            if_err!(err = host.dismiss_dialog(handle),
                support::log_warn(&format!("dismissDialog(handle {handle}) failed: {err}")););
        }
    }

    fn install_shortcuts(&mut self, root: EltId, shortcuts: &[crate::shortcut::Shortcut]) {
        let window = self.window_stack.last().copied().unwrap_or(root);
        if shortcuts.is_empty() {
            self.window_shortcuts.remove(&window);
        } else {
            self.window_shortcuts.insert(window, (root, shortcuts.to_vec()));
        }
        self.push_window_shortcuts(window);
    }

    fn install_menu_bar(&mut self, _root: EltId, _entries: &[crate::menu::MenuBarEntry]) {
        // Android has no application menu bar, matching the iOS no-op.
    }

    fn install_tool_bar(&mut self, root: EltId, config: &crate::toolbar::ToolBarConfig) {
        let Some(root_handle) = self.id_to_handle.get(&root).copied() else {
            support::log_warn("install_tool_bar skipped: main window handle missing");
            return;
        };
        let window_handle = self.main_window.and_then(|window| self.id_to_handle.get(&window).copied())
            .unwrap_or(root_handle);
        guard_some!(host = self.host.as_ref());
        if config.hidden {
            widgets::toolbar::remove(host);
            self.set_toolbar_shortcuts(window_handle, root_handle, &[]);
            return;
        }

        let bottom = config.position.trim().eq_ignore_ascii_case("bottom");
        let mut items = Vec::new();
        let mut toolbar_shortcuts = Vec::new();
        for item in &config.items {
            if item.separator {
                items.push(widgets::toolbar::ToolbarItemSpec {
                    separator: true, ..Default::default()
                });
                continue;
            }
            let has_action = item.action.as_deref().is_some_and(|name| !name.is_empty());
            if item.label.is_empty() && !has_action && item.icon.is_none() && item.tooltip.is_none()
                && item.shortcut.is_none() && item.checked.is_none() {
                continue;
            }
            let enabled = has_action && item.children.is_empty();
            let action = item.action.clone().unwrap_or_default();
            let icon = item.icon.as_deref().filter(|name| !name.is_empty()).and_then(crate::icon::icon_bytes);
            if enabled {
                if_some!((key, mods) = item.shortcut.as_deref().and_then(chrome::parse_shortcut_spec),
                    toolbar_shortcuts.push(chrome::ToolbarShortcut { key, mods, action: action.clone() }););
            }
            items.push(widgets::toolbar::ToolbarItemSpec {
                separator: false, label: item.label.clone(), action, tooltip: item.tooltip.clone().unwrap_or_default(),
                enabled, checked: item.checked == Some(true), has_checked: item.checked.is_some(), icon,
            });
        }
        if !items.iter().any(|item| !item.separator) {
            widgets::toolbar::remove(host);
            self.set_toolbar_shortcuts(window_handle, root_handle, &[]);
            return;
        }
        match widgets::toolbar::install(host, root_handle, &config.label, bottom, items) {
            Ok(()) => self.set_toolbar_shortcuts(window_handle, root_handle, &toolbar_shortcuts), Err(err) => {
                support::log_error(&format!("installToolbar failed: {err}"));
                self.set_toolbar_shortcuts(window_handle, root_handle, &[]);
            }
        }
    }

    fn install_tray_icon(&mut self, _root: EltId, _config: &crate::tray::TrayIconConfig) {
        // Android has no system tray, matching the iOS no-op.
    }

    fn quit(&mut self) {
        guard_if!(self.quitting);
        self.quitting = true;
        self.shared.request_quit();
        if let Some(host) = self.host.as_ref() {
            // Interactive/requested quit must not leave the Activity frozen.
            if_err!(err = host.finish_host(), support::log_warn(&format!("finishHost during quit failed: {err}")););
        }
    }
}

impl Backend for AndroidBackend {
    fn set_event_handler<F>(&mut self, f: F)
    where
        F: FnMut(&mut AndroidBackend, EltId, Event) + 'static, {
        self.event_handler = Some(Box::new(f));
    }

    fn unmask_event(&mut self, _id: EltId, _kind: EventKind) {}

    fn show_window(&mut self) {
        guard_if!(self.quitting);
        if let Some(main) = self.main_window.or_else(|| self.window_stack.first().copied()) {
            if_some!(entry = self.windows.get_mut(&main), entry.on_screen = true;);
        }
        if_some!((width_px, height_px) = self.shared.content_px(),
            support::log_info(&format!("show_window content={}x{}px density={}", width_px, height_px, self.density)););
    }

    fn run_event_loop(&mut self) {
        if self.quitting || self.shared.is_quit_requested() {
            self.quitting = true;
            return;
        }
        let Some(host) = self.host.as_ref() else {
            support::log_error("Android event loop skipped: no bound host runtime");
            self.quitting = true;
            return;
        };
        // Everything up to here (create, props, first and post-show layouts,
        // on_init) has been applied synchronously on the Java UI thread. Tell
        // the host the frame is ready so a snapshot run can capture it.
        if_err!(err = host.notify_ready(), support::log_error(&format!("notifyReady failed: {err}")););
        while !self.quitting {
            let batch = self.shared.wait_batch();
            if batch.quit {
                self.quitting = true;
                break;
            }
            self.pump_batch(batch);
        }
        self.shared.mark_finished();
        support::log_info(&format!("event loop exited session={}", self.session));
    }
}
