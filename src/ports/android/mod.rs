//! Native Android backend for rsfusion.
//!
//! Structure:
//! - The rsfusion core runs on a dedicated Rust thread started by the minimal
//!   Java host harness. This module never touches Android Views directly; all
//!   view work crosses the JNI bridge in `bridge` and executes synchronously on
//!   the Java UI thread.
//! - Java input/layout callbacks only enqueue `NativeEvent`s into the shared
//!   queue (`bridge::SharedState`) and wake this thread's condition variable.
//!   `run_event_loop` drains that queue and dispatches events into the active
//!   view/tree on the Rust thread, exactly like the desktop ports.
//! - The same event pump is deliberately separable from the main loop: a later
//!   slice can block in `exec_modal` waiting on a modal result while still
//!   calling the pump for incoming events. The Java UI thread stays responsive
//!   because Java callbacks never wait on Rust.
//!
//! Geometry is carried in density-independent units (dp) by the shared layout
//! engine. The port converts dp to pixels when applying geometry and converts
//! native measurements (px) back to dp for size hints using the density the
//! Java host reports at startup.
//!
//! Panic safety: every event handler invocation is wrapped in
//! `panic_guard::catch_handler`; exported JNI entry points live in the harness
//! and have the same guards. No Rust panic may unwind across JNI.

mod bridge;
mod support;
mod widgets;

use crate::canvas::{FontMetrics, FontSpec};
use crate::menu::MenuItem;
use crate::ports::{Backend, MsgBoxKind, Services};
use crate::tree::{EltId, Event, EventKind, InboundUpdate, OutboundUpdate, WidgetKind};
use crate::types::*;
use bridge::NativeEvent;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

fn android_measure_text(font: &FontSpec, text: &str) -> (i32, i32) {
    if let Some(host) = bridge::current_core_host() {
        if let Ok((width_px, height_px)) = host.measure_text_px(
            &font.family,
            font.size as f32,
            font.bold,
            font.italic,
            font.underline,
            text,
        ) {
            let density = host.density;
            return (
                support::px_to_dp_ceil(width_px as f64, density),
                support::px_to_dp_ceil(height_px as f64, density),
            );
        }
    }
    let metrics = FontMetrics::fallback(font);
    let char_w = if font.family.eq_ignore_ascii_case("monospace") {
        (font.size.max(12) * 8 / 14).max(1)
    } else {
        (font.size.max(12) * 7 / 12).max(1)
    };
    (text.chars().count() as i32 * char_w, metrics.height)
}

fn android_font_metrics(font: &FontSpec) -> FontMetrics {
    if let Some(host) = bridge::current_core_host() {
        if let Ok((height_px, ascent_px, descent_px)) = host.font_metrics_px(
            &font.family,
            font.size as f32,
            font.bold,
            font.italic,
            font.underline,
        ) {
            let density = host.density;
            let height = support::px_to_dp_ceil(height_px as f64, density).max(1);
            let ascent = support::px_to_dp_ceil(ascent_px as f64, density);
            let descent = support::px_to_dp_ceil(descent_px as f64, density);
            return FontMetrics {
                height: height.max(ascent + descent),
                ascent,
                descent,
            };
        }
    }
    FontMetrics::fallback(font)
}

/// Initialize the JNI bridge from the harness's fixed `nativeStart` export.
/// Called on the Java UI thread before the Rust core thread is spawned. Returns
/// the fresh session id that binds this host to one core run.
pub fn init_bridge(
    env: &mut jni::JNIEnv<'_>,
    ui: &jni::objects::JObject<'_>,
) -> Result<u64, String> {
    bridge::init(env, ui)
}

/// Bind the calling Rust core thread to the host session returned by
/// [`init_bridge`]. Called by the harness before the example's `main()`.
pub fn enter_core_session(session: u64) {
    bridge::set_core_session(session);
}

/// Java click callback entry point (non-blocking; queues an event for the
/// matching session only, ignoring stale Activities).
pub fn handle_click(session: u64, handle: u64) {
    bridge::handle_click(session, handle);
}

/// Java content-area resize callback entry point (non-blocking, session-bound).
pub fn handle_content_resized(session: u64, width: i32, height: i32) {
    bridge::handle_content_resized(session, width, height);
}

/// General Java widget-event callback entry point (non-blocking, session-bound).
/// `code` is the stable event-kind ABI shared with `NativeWidgets.java`.
#[allow(clippy::too_many_arguments)]
pub fn handle_event(
    session: u64,
    handle: u64,
    code: i32,
    int_arg: i32,
    long_arg: i64,
    double_arg: f64,
    text: Option<String>,
) {
    bridge::handle_event(session, handle, code, int_arg, long_arg, double_arg, text);
}

/// Ask the matching Android backend session to stop (snapshot completion /
/// Activity teardown). Safe to call from any thread; stale sessions are ignored.
pub fn request_quit(session: u64) {
    bridge::request_quit_from_java(session);
}

/// Clean up a host session when its core thread exits (normal return or caught
/// panic), scheduling idempotent Java host teardown/finish and releasing the
/// runtime/GlobalRef.
pub fn session_finished(session: u64) {
    bridge::finish_session(session);
}

/// Log a diagnostic line with the shared `rsfusion` logcat tag.
pub fn log_info(message: &str) {
    support::log_info(message);
}

/// Log an error line with the shared `rsfusion` logcat tag.
pub fn log_error(message: &str) {
    support::log_error(message);
}

/// Launch the platform's Android backend for an example's view.
pub fn run<V: crate::runner::IntoView + 'static>(view: V) {
    crate::runner::run_with(view, AndroidBackend::new());
}

/// Open a URL through an Android VIEW intent (called from `rsfusion::open_url`).
pub fn open_url(url: &str) {
    if let Some(host) = bridge::current_core_host() {
        host.open_url(url);
    } else {
        support::log_warn(&format!(
            "open_url({url}) called without a bound Android host session"
        ));
    }
}

pub struct AndroidBackend {
    host: Option<Arc<bridge::HostRuntime>>,
    session: u64,
    shared: Arc<bridge::SharedState>,
    density: f32,
    theme: crate::theme::Theme,
    event_handler: Option<Box<dyn FnMut(&mut AndroidBackend, EltId, Event)>>,
    /// Backend-assigned ids handed to Java. Using a fresh handle per node avoids
    /// colliding node numbers between the main tree and future dialog trees,
    /// and keeps Java callbacks from ever carrying a Rust pointer.
    id_to_handle: HashMap<EltId, u64>,
    handle_to_id: HashMap<u64, EltId>,
    kinds: HashMap<EltId, WidgetKind>,
    widget_parents: HashMap<EltId, Option<EltId>>,
    widget_children: HashMap<EltId, Vec<EltId>>,
    widget_visible: HashMap<EltId, bool>,
    widget_enabled: HashMap<EltId, bool>,
    scroll_bar_horizontal: HashMap<EltId, bool>,
    image_states: HashMap<EltId, widgets::image::ImageState>,
    next_handle: u64,
    root_id: Option<EltId>,
    pending_outbound: Vec<OutboundUpdate>,
    on_screen: bool,
    quitting: bool,
}

impl AndroidBackend {
    pub fn new() -> Self {
        let session = bridge::current_core_session();
        let host = bridge::runtime_for_session(session);
        // Capture the runtime and density once for the lifetime of this backend;
        // subsequent JNI calls use this bound host, never a global lookup.
        let (shared, density, theme) = match host.as_ref() {
            Some(host) => (Arc::clone(&host.shared), host.density, host.theme.clone()),
            None => {
                support::log_error(&format!(
                    "AndroidBackend::new called without a bound host session (session {session})"
                ));
                (
                    Arc::new(bridge::SharedState::new(None)),
                    1.0,
                    crate::theme::Theme::light(),
                )
            }
        };
        Self {
            host,
            session,
            shared,
            density,
            theme,
            event_handler: None,
            id_to_handle: HashMap::new(),
            handle_to_id: HashMap::new(),
            kinds: HashMap::new(),
            widget_parents: HashMap::new(),
            widget_children: HashMap::new(),
            widget_visible: HashMap::new(),
            widget_enabled: HashMap::new(),
            scroll_bar_horizontal: HashMap::new(),
            image_states: HashMap::new(),
            next_handle: 1,
            root_id: None,
            pending_outbound: Vec::new(),
            on_screen: false,
            quitting: false,
        }
    }

    pub(super) fn density(&self) -> f32 {
        self.density
    }

    pub(in crate::ports::android) fn host(&self) -> Option<&bridge::HostRuntime> {
        self.host.as_deref()
    }

    pub(in crate::ports::android) fn ui_font(&self) -> crate::canvas::FontSpec {
        self.theme.ui_font.clone()
    }

    pub(super) fn scroll_bar_horizontal(&self, id: EltId) -> bool {
        self.scroll_bar_horizontal.get(&id).copied().unwrap_or(false)
    }

    pub(super) fn set_scroll_bar_horizontal(&mut self, id: EltId, horizontal: bool) {
        self.scroll_bar_horizontal.insert(id, horizontal);
    }

    fn create_widget(&mut self, id: EltId, parent: Option<EltId>, kind: WidgetKind) {
        let handle = self.next_handle;
        self.next_handle = self.next_handle.saturating_add(1);
        self.id_to_handle.insert(id, handle);
        self.handle_to_id.insert(handle, id);
        self.kinds.insert(id, kind);
        self.image_states.remove(&id);
        // Root nodes have no parent (usually Window, but a non-Window root is
        // valid too); Tick/Resized must target whichever node is the root.
        if self.root_id.is_none() && parent.is_none() {
            self.root_id = Some(id);
        }
        self.widget_parents.insert(id, parent);
        self.widget_visible.insert(id, true);
        self.widget_enabled.insert(id, true);
        if let Some(parent) = parent {
            self.widget_children.entry(parent).or_default().push(id);
        }
        let parent_handle = parent.and_then(|parent| self.id_to_handle.get(&parent).copied());
        widgets::create(self, kind, handle, parent_handle);
        let visible = self.effective_visible(id);
        let enabled = self.effective_enabled(id);
        if let Some(host) = self.host.as_ref() {
            if !visible {
                if let Err(err) = host.set_visible(handle, false) {
                    support::log_error(&format!("setVisible(handle {handle}) failed: {err}"));
                }
            }
            if !enabled {
                if let Err(err) = host.set_enabled(handle, false) {
                    support::log_error(&format!("setEnabled(handle {handle}) failed: {err}"));
                }
            }
        }
    }

    fn destroy_widget(&mut self, id: EltId) {
        self.kinds.remove(&id);
        self.image_states.remove(&id);
        self.scroll_bar_horizontal.remove(&id);
        self.unregister_widget(id);
        if let Some(handle) = self.id_to_handle.remove(&id) {
            self.handle_to_id.remove(&handle);
            if let Some(host) = self.host.as_ref() {
                if let Err(err) = host.destroy_view(handle) {
                    support::log_error(&format!("destroyView(handle {handle}) failed: {err}"));
                }
            }
        }
        if self.root_id == Some(id) {
            self.root_id = None;
        }
    }

    fn unregister_widget(&mut self, id: EltId) {
        if let Some(Some(parent)) = self.widget_parents.remove(&id) {
            if let Some(children) = self.widget_children.get_mut(&parent) {
                children.retain(|&child| child != id);
            }
        }
        if let Some(children) = self.widget_children.remove(&id) {
            for child in children {
                if let Some(parent) = self.widget_parents.get_mut(&child) {
                    *parent = None;
                }
            }
        }
        self.widget_visible.remove(&id);
        self.widget_enabled.remove(&id);
    }

    fn effective_visible(&self, id: EltId) -> bool {
        let mut current = Some(id);
        while let Some(node) = current {
            if !self.widget_visible.get(&node).copied().unwrap_or(true) {
                return false;
            }
            current = self.widget_parents.get(&node).copied().flatten();
        }
        true
    }

    fn apply_widget_visibility(&self, root: EltId) {
        let ancestor_visible = self
            .widget_parents
            .get(&root)
            .copied()
            .flatten()
            .is_none_or(|parent| self.effective_visible(parent));
        let mut stack = vec![(root, ancestor_visible)];
        while let Some((id, ancestors_visible)) = stack.pop() {
            let own_visible = self.widget_visible.get(&id).copied().unwrap_or(true);
            let visible = ancestors_visible && own_visible;
            if let (Some(handle), Some(host)) =
                (self.id_to_handle.get(&id).copied(), self.host.as_ref())
            {
                if let Err(err) = host.set_visible(handle, visible) {
                    support::log_error(&format!("setVisible(handle {handle}) failed: {err}"));
                }
            }
            if let Some(children) = self.widget_children.get(&id) {
                for &child in children.iter().rev() {
                    stack.push((child, visible));
                }
            }
        }
    }

    fn set_widget_visible(&mut self, id: EltId, visible: bool) {
        self.widget_visible.insert(id, visible);
        self.apply_widget_visibility(id);
    }

    fn effective_enabled(&self, id: EltId) -> bool {
        let mut current = Some(id);
        while let Some(node) = current {
            if !self.widget_enabled.get(&node).copied().unwrap_or(true) {
                return false;
            }
            current = self.widget_parents.get(&node).copied().flatten();
        }
        true
    }

    fn apply_widget_enabled(&self, root: EltId) {
        let ancestor_enabled = self
            .widget_parents
            .get(&root)
            .copied()
            .flatten()
            .is_none_or(|parent| self.effective_enabled(parent));
        let mut stack = vec![(root, ancestor_enabled)];
        while let Some((id, ancestors_enabled)) = stack.pop() {
            let own_enabled = self.widget_enabled.get(&id).copied().unwrap_or(true);
            let enabled = ancestors_enabled && own_enabled;
            if let (Some(handle), Some(host)) =
                (self.id_to_handle.get(&id).copied(), self.host.as_ref())
            {
                if let Err(err) = host.set_enabled(handle, enabled) {
                    support::log_error(&format!("setEnabled(handle {handle}) failed: {err}"));
                }
            }
            if let Some(children) = self.widget_children.get(&id) {
                for &child in children.iter().rev() {
                    stack.push((child, enabled));
                }
            }
        }
    }

    fn set_widget_enabled(&mut self, id: EltId, enabled: bool) {
        self.widget_enabled.insert(id, enabled);
        self.apply_widget_enabled(id);
    }

    fn apply_prop(&mut self, id: EltId, prop: PropKind, value: PropValue) {
        let Some(kind) = self.kinds.get(&id).copied() else {
            return;
        };
        let Some(handle) = self.id_to_handle.get(&id).copied() else {
            return;
        };
        if let (PropKind::Visible, PropValue::Bool(visible)) = (&prop, &value) {
            self.set_widget_visible(id, *visible);
            return;
        }
        if let (PropKind::Enabled, PropValue::Bool(enabled)) = (&prop, &value) {
            self.set_widget_enabled(id, *enabled);
            return;
        }
        if widgets::apply(self, id, handle, kind, prop, &value) {
            return;
        }
        // Properties not yet implemented by the slice-0 widget set (icons,
        // tooltips, alignment, …) are accepted as no-ops; later slices extend
        // the widget modules without changing the bridge or runner.
        if matches!(
            prop,
            PropKind::Geometry | PropKind::Visible | PropKind::Enabled
        ) {
            support::log_warn(&format!(
                "unhandled core prop {prop:?} for {kind:?} handle {handle}"
            ));
        }
    }

    fn fire_event(&mut self, id: EltId, event: Event) {
        let Some(handler) = self.event_handler.as_mut() else {
            return;
        };
        let handler_ptr: *mut Box<dyn FnMut(&mut AndroidBackend, EltId, Event)> = handler;
        let result = crate::panic_guard::catch_handler(|| {
            // SAFETY: `handler` lives in `self.event_handler` for the duration
            // of the call and is not moved or replaced here. The runner's
            // event dispatch is re-entrant by contract; the backend keeps no
            // ordinary references across the call.
            unsafe { (*handler_ptr)(self, id, event) };
        });
        if let Err(message) = result {
            support::log_error(&format!(
                "panic caught in Android event handler (id {id:?}): {message}"
            ));
        }
    }

    fn fire_root(&mut self, event: Event) {
        if let Some(root) = self.root_id {
            self.fire_event(root, event);
        }
    }

    /// Dispatch one batch of queued native events. Split out so a future modal
    /// loop can pump events while waiting for a dialog response without
    /// duplicating the main event loop.
    fn pump_batch(&mut self, batch: bridge::EventBatch) {
        if batch.quit {
            self.quitting = true;
            return;
        }
        if batch.tick {
            self.fire_root(Event::Tick);
        }
        for event in batch.events {
            if self.quitting {
                break;
            }
            match event {
                NativeEvent::Click(handle) => {
                    if let Some(id) = self.handle_to_id.get(&handle).copied() {
                        self.fire_event(id, Event::Clicked);
                    }
                }
                NativeEvent::TextChanged(handle, text) => {
                    if let Some(id) = self.handle_to_id.get(&handle).copied() {
                        self.fire_event(id, Event::TextChanged(text));
                    }
                }
                NativeEvent::SelectionChanged(handle, selection) => {
                    if let Some(id) = self.handle_to_id.get(&handle).copied() {
                        self.fire_event(id, Event::SelectionChanged(selection));
                    }
                }
                NativeEvent::CheckToggled(handle, checked) => {
                    if let Some(id) = self.handle_to_id.get(&handle).copied() {
                        self.fire_event(id, Event::CheckToggled(checked));
                    }
                }
                NativeEvent::ValueChanged(handle, value) => {
                    if let Some(id) = self.handle_to_id.get(&handle).copied() {
                        self.fire_event(id, Event::ValueChanged(value));
                    }
                }
                NativeEvent::ValueChangedFloat(handle, value) => {
                    if let Some(id) = self.handle_to_id.get(&handle).copied() {
                        self.fire_event(id, Event::ValueChangedFloat(value));
                    }
                }
                NativeEvent::TabChanged(handle, tab) => {
                    if let Some(id) = self.handle_to_id.get(&handle).copied() {
                        self.fire_event(id, Event::TabChanged(tab));
                    }
                }
                NativeEvent::RowClicked(handle, row) => {
                    if let Some(id) = self.handle_to_id.get(&handle).copied() {
                        self.fire_event(id, Event::RowClicked(row));
                    }
                }
                NativeEvent::RowDoubleClicked(handle, row) => {
                    if let Some(id) = self.handle_to_id.get(&handle).copied() {
                        self.fire_event(id, Event::RowDoubleClicked(row));
                    }
                }
                NativeEvent::RowRightClicked(handle, row) => {
                    if let Some(id) = self.handle_to_id.get(&handle).copied() {
                        self.fire_event(id, Event::RowRightClicked(row));
                    }
                }
                NativeEvent::HeaderClicked(handle, column) => {
                    if let Some(id) = self.handle_to_id.get(&handle).copied() {
                        self.fire_event(id, Event::HeaderClicked(column));
                    }
                }
                NativeEvent::ContextMenuRequest(handle, row, x, y) => {
                    if let Some(id) = self.handle_to_id.get(&handle).copied() {
                        self.fire_event(id, Event::ContextMenuRequest { row, x, y });
                    }
                }
                NativeEvent::Input(handle, input) => {
                    if let Some(id) = self.handle_to_id.get(&handle).copied() {
                        self.fire_event(id, Event::Input(input));
                    }
                }
                NativeEvent::OpenUrl(url) => {
                    crate::open_url(&url);
                }
                NativeEvent::Resize => {
                    // `content_size()` reads the size already stored in the
                    // shared queue state, so the runner's resize flush lays
                    // out against the new content area.
                    self.fire_root(Event::Resized);
                }
            }
        }
    }
}

impl Default for AndroidBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for AndroidBackend {
    fn drop(&mut self) {
        self.shared.mark_finished();
        if let Some(host) = self.host.take() {
            // Tell Java to tear down its views and finish the Activity. This is
            // a posted/idempotent call, so it is safe from the Rust core thread
            // and still lets any snapshot capture complete first.
            if let Err(err) = host.finish_host() {
                support::log_warn(&format!("finishHost during Android teardown failed: {err}"));
            }
            bridge::remove_session(host.session);
            // `host` (and its JNI GlobalRef) drops here on the attached core
            // thread.
            drop(host);
        } else {
            bridge::remove_session(self.session);
        }
    }
}

impl Services for AndroidBackend {
    fn push_updates(&mut self, updates: Vec<InboundUpdate>) {
        for update in updates {
            match update {
                InboundUpdate::Create { id, parent, kind } => {
                    self.create_widget(id, parent, kind);
                }
                InboundUpdate::Destroy { id } => self.destroy_widget(id),
                InboundUpdate::SetProp {
                    id,
                    prop: (kind, value),
                } => self.apply_prop(id, kind, value),
                InboundUpdate::SetCell {
                    table,
                    child,
                    row,
                    column,
                } => {
                    if let Some(host) = self.host.as_ref() {
                        let table_handle = self.id_to_handle.get(&table).copied();
                        let child_handle = self.id_to_handle.get(&child).copied();
                        if let (Some(table_handle), Some(child_handle)) =
                            (table_handle, child_handle)
                        {
                            let row = row.min(i32::MAX as usize) as i32;
                            let column = column.min(i32::MAX as usize) as i32;
                            if let Err(err) = host.set_table_cell(
                                table_handle,
                                child_handle,
                                row,
                                column,
                            ) {
                                support::log_error(&format!(
                                    "setTableCell(table {table_handle}, child {child_handle}) failed: {err}"
                                ));
                            }
                        }
                    }
                }
                InboundUpdate::SetShortcuts { .. } => {
                    // Hardware keyboard shortcuts are not part of slice 0.
                }
            }
        }
    }

    fn pull_updates(&mut self) -> Vec<OutboundUpdate> {
        std::mem::take(&mut self.pending_outbound)
    }

    fn process_events(&mut self) {
        // The event loop owns the condition-variable pump.
    }

    fn query(&self, id: EltId, what: QueryKind) -> (i32, i32) {
        let kind = self.kinds.get(&id).copied();
        let Some(handle) = self.id_to_handle.get(&id).copied() else {
            return support::fallback_query(kind, what);
        };
        if let Some(kind) = kind {
            if let Some(size) = widgets::query(self, id, kind, handle, what) {
                return size;
            }
        }
        match kind {
            Some(WidgetKind::Container | WidgetKind::Window | WidgetKind::Spacer) => (0, 0),
            Some(WidgetKind::HLine) => (0, 2),
            Some(WidgetKind::VLine) => (2, 0),
            _ => support::fallback_query(kind, what),
        }
    }

    fn msgbox(&mut self, kind: MsgBoxKind, title: &str, msg: &str) {
        let line = format!("msgbox [{kind:?}] {title}: {msg}");
        match kind {
            MsgBoxKind::Info => support::log_info(&line),
            MsgBoxKind::Warning => support::log_warn(&line),
            MsgBoxKind::Error => support::log_error(&line),
        }
    }

    fn confirm(&mut self, title: &str, msg: &str) -> bool {
        support::log_warn(&format!(
            "confirm not implemented in slice 0: {title}: {msg}"
        ));
        false
    }

    fn open_file_dialog(&mut self, title: &str, _filter: &str) -> Option<PathBuf> {
        support::log_warn(&format!(
            "open_file_dialog not implemented in slice 0: {title}"
        ));
        None
    }

    fn save_file_dialog(&mut self, title: &str, _filter: &str) -> Option<PathBuf> {
        support::log_warn(&format!(
            "save_file_dialog not implemented in slice 0: {title}"
        ));
        None
    }

    fn pick_directory_dialog(&mut self, title: &str) -> Option<PathBuf> {
        support::log_warn(&format!(
            "pick_directory_dialog not implemented in slice 0: {title}"
        ));
        None
    }

    fn set_clipboard_text(&mut self, text: &str) {
        if let Some(host) = self.host.as_ref() {
            host.set_clipboard_text(text);
        }
    }

    fn get_clipboard_text(&mut self) -> Option<String> {
        self.host
            .as_ref()
            .and_then(|host| host.get_clipboard_text())
    }

    fn show_context_menu(&mut self, _items: &[MenuItem]) -> Option<usize> {
        support::log_warn("context menu not implemented in slice 0");
        None
    }

    fn color_dialog(&mut self, _initial: Color) -> Option<Color> {
        support::log_warn("color dialog not implemented in slice 0");
        None
    }

    fn font_dialog(&mut self, _initial: Font) -> Option<Font> {
        support::log_warn("font dialog not implemented in slice 0");
        None
    }

    fn input_text(
        &mut self,
        title: &str,
        label: &str,
        _initial: &str,
        _password: bool,
    ) -> Option<String> {
        support::log_warn(&format!(
            "input_text not implemented in slice 0: {title}: {label}"
        ));
        None
    }

    fn input_int(
        &mut self,
        title: &str,
        label: &str,
        _initial: i64,
        _min: i64,
        _max: i64,
        _step: i64,
    ) -> Option<i64> {
        support::log_warn(&format!(
            "input_int not implemented in slice 0: {title}: {label}"
        ));
        None
    }

    fn input_double(
        &mut self,
        title: &str,
        label: &str,
        _initial: f64,
        _min: f64,
        _max: f64,
        _decimals: i32,
    ) -> Option<f64> {
        support::log_warn(&format!(
            "input_double not implemented in slice 0: {title}: {label}"
        ));
        None
    }

    fn input_item(
        &mut self,
        title: &str,
        label: &str,
        _items: &[String],
        _current: usize,
        _editable: bool,
    ) -> Option<usize> {
        support::log_warn(&format!(
            "input_item not implemented in slice 0: {title}: {label}"
        ));
        None
    }

    fn progress_dialog_open(
        &mut self,
        title: &str,
        label: &str,
        _min: i64,
        _max: i64,
        _cancelable: bool,
    ) -> u64 {
        support::log_warn(&format!(
            "progress_dialog_open not implemented in slice 0: {title}: {label}"
        ));
        0
    }

    fn progress_dialog_set_value(&mut self, _id: u64, _value: i64, _label: &str) {}

    fn progress_dialog_cancelled(&self, _id: u64) -> bool {
        false
    }

    fn progress_dialog_close(&mut self, _id: u64) -> bool {
        false
    }

    fn window_handle(&self) -> WindowHandle {
        WindowHandle(self as *const Self as usize)
    }

    fn style_name(&self) -> String {
        "android".to_string()
    }

    fn natural_button_size(
        &self,
        text: Option<&str>,
        _icon: Option<&str>,
        _icon_size: i32,
        flat: bool,
    ) -> (i32, i32) {
        if let Some(host) = self.host.as_ref() {
            if let Ok((width_px, height_px)) = host.measure_button_px(text.unwrap_or(""), flat) {
                let width = support::px_to_dp_ceil(width_px as f64, self.density).max(1);
                let height = support::px_to_dp_ceil(height_px as f64, self.density).max(1);
                return (width, height);
            }
        }
        let chars = text.map(|text| text.chars().count()).unwrap_or(0) as i32;
        ((chars * 8 + 32).max(44), 48)
    }

    fn theme(&self) -> crate::theme::Theme {
        self.theme.clone()
    }

    fn theme_refresher(&self) -> Option<fn() -> crate::theme::Theme> {
        Some(bridge::current_theme)
    }

    fn text_metrics_resolver(&self) -> Option<crate::canvas::TextMetricsResolver> {
        Some((android_measure_text, android_font_metrics))
    }

    fn measure_text(&self, font: &FontSpec, text: &str) -> (i32, i32) {
        android_measure_text(font, text)
    }

    fn font_metrics(&self, font: &FontSpec) -> crate::canvas::FontMetrics {
        android_font_metrics(font)
    }

    fn content_size(&self) -> Option<(i32, i32)> {
        if !self.on_screen {
            return None;
        }
        let (width_px, height_px) = self.shared.content_px()?;
        let width = support::px_to_dp_floor(width_px as f64, self.density);
        let height = support::px_to_dp_floor(height_px as f64, self.density);
        (width > 0 && height > 0).then_some((width, height))
    }

    fn wake(&self) {
        self.shared.request_tick();
    }

    fn waker(&self) -> crate::mpsc::Waker {
        let shared = Arc::clone(&self.shared);
        crate::mpsc::Waker::new(move || {
            shared.request_tick();
        })
    }

    fn exec_modal(&mut self, id: EltId) -> bool {
        // Slice 0 has no dialog implementation. The pump (`pump_batch` +
        // `SharedState::wait_batch`) is already re-entrant enough to block this
        // Rust thread until Java posts a dialog result in a later slice while
        // the Java UI thread keeps running its Looper.
        support::log_warn(&format!(
            "exec_modal not implemented in slice 0 (id {id:?})"
        ));
        false
    }

    fn end_modal(&mut self, _accept: bool) {}

    fn install_shortcuts(&mut self, _root: EltId, _shortcuts: &[crate::shortcut::Shortcut]) {}

    fn install_menu_bar(&mut self, _root: EltId, _entries: &[crate::menu::MenuBarEntry]) {}

    fn install_tool_bar(&mut self, _root: EltId, _config: &crate::toolbar::ToolBarConfig) {}

    fn install_tray_icon(&mut self, _root: EltId, _config: &crate::tray::TrayIconConfig) {}

    fn quit(&mut self) {
        if self.quitting {
            return;
        }
        self.quitting = true;
        self.shared.request_quit();
        if let Some(host) = self.host.as_ref() {
            // Interactive/requested quit must not leave the Activity frozen.
            if let Err(err) = host.finish_host() {
                support::log_warn(&format!("finishHost during quit failed: {err}"));
            }
        }
    }
}

impl Backend for AndroidBackend {
    fn set_event_handler<F>(&mut self, f: F)
    where
        F: FnMut(&mut AndroidBackend, EltId, Event) + 'static,
    {
        self.event_handler = Some(Box::new(f));
    }

    fn unmask_event(&mut self, _id: EltId, _kind: EventKind) {}

    fn show_window(&mut self) {
        if self.quitting {
            return;
        }
        self.on_screen = true;
        if let Some((width_px, height_px)) = self.shared.content_px() {
            support::log_info(&format!(
                "show_window content={}x{}px density={}",
                width_px, height_px, self.density
            ));
        }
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
        if let Err(err) = host.notify_ready() {
            support::log_error(&format!("notifyReady failed: {err}"));
        }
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
