//! The JNI bridge between the Rust Android port and the minimal Java host.
//!
//! Threading and lifetime rules:
//! - The Java UI thread owns every Android View. Methods on `NativeUi` called
//!   from here dispatch to the main Looper and block the Rust core thread until
//!   the task has run; the UI thread never waits on the Rust thread in return.
//! - Java-to-Rust callbacks (clicks, content resizes, stop requests) execute on
//!   the Java UI thread and only touch `SharedState`: they append to the event
//!   queue and notify the condition variable without calling back into Java.
//!   The Rust core thread consumes the queue in `run_event_loop` and dispatches
//!   into the active view/tree on that thread only.
//! - Ids passed to Java are backend-assigned handles, never Rust pointers, so a
//!   late click or layout callback cannot dangle into dropped backend state.
//! - Every Android host run gets a fresh session id, installed into the Java
//!   `NativeUi` before its core thread starts. Java callbacks carry the session
//!   id back, and each `AndroidBackend` holds its own `Arc<HostRuntime>` instead
//!   of looking up a process-global host per JNI call. A recreated Activity
//!   therefore cannot receive work from, or steer, an older core run; old
//!   sessions are ignored and asked to stop. On teardown the runtime is removed
//!   from the registry, its Java views are torn down via `finishHost`, and the
//!   global reference is released.
//! - Every JNI call happens on behalf of the Rust core thread. The thread is
//!   attached permanently on first use (jni-rs detaches it when it exits). No
//!   Rust panic may unwind across a JNI boundary; the harness wraps the exported
//!   entry points with `panic_guard`, and the bridge only returns `Result`s.

use jni::objects::{GlobalRef, JObject, JString, JValue};
use jni::sys::{jboolean, jint, jlong};
use jni::{JNIEnv, JavaVM};
use std::cell::Cell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use super::support;

/// Events posted from the Java UI thread into the Rust core thread.
#[derive(Debug)]
pub(super) enum NativeEvent {
    Click(u64),
    TextChanged(u64, String),
    SelectionChanged(u64, Vec<usize>),
    CheckToggled(u64, bool),
    ValueChanged(u64, i64),
    ValueChangedFloat(u64, f64),
    TabChanged(u64, usize),
    RowClicked(u64, usize),
    RowDoubleClicked(u64, usize),
    RowRightClicked(u64, usize),
    HeaderClicked(u64, usize),
    ContextMenuRequest(u64, Option<usize>, Option<i32>, Option<i32>),
    WindowCancelled(u64),
    WindowResized(u64, i32, i32),
    ShortcutTriggered(u64, bool, String),
    Input(u64, crate::input::InputEvent),
    OpenUrl(String),
    Resize,
}

pub(super) struct EventBatch {
    pub(super) quit: bool,
    pub(super) tick: bool,
    pub(super) events: Vec<NativeEvent>,
}

/// Result posted back by a Java services dialog. Responses are keyed by the
/// Rust-assigned request id and only accepted while that request is active.
#[derive(Debug)]
pub(super) struct DialogResponse {
    pub(super) code: i32,
    pub(super) int_arg: i32,
    pub(super) long_arg: i64,
    pub(super) double_arg: f64,
    pub(super) text: Option<String>,
}

struct QueueInner {
    events: VecDeque<NativeEvent>,
    tick_pending: bool,
    quit_requested: bool,
    finished: bool,
    content_px: Option<(i32, i32)>,
    active_dialog_requests: HashSet<u64>,
    dialog_responses: HashMap<u64, DialogResponse>,
    active_progress: HashSet<u64>,
    progress_cancelled: HashSet<u64>,
}

/// Cross-thread control/event queue shared by the Rust backend, its `Waker`
/// handles and the Java callbacks. It owns no raw pointers and can outlive the
/// `AndroidBackend` during teardown safely.
pub(super) struct SharedState {
    inner: Mutex<QueueInner>,
    wake: Condvar,
}

impl SharedState {
    pub(super) fn new(content_px: Option<(i32, i32)>) -> Self {
        Self {
            inner: Mutex::new(QueueInner {
                events: VecDeque::new(),
                tick_pending: false,
                quit_requested: false,
                finished: false,
                content_px,
                active_dialog_requests: HashSet::new(),
                dialog_responses: HashMap::new(),
                active_progress: HashSet::new(),
                progress_cancelled: HashSet::new(),
            }),
            wake: Condvar::new(),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, QueueInner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn content_px(&self) -> Option<(i32, i32)> {
        self.lock().content_px
    }

    pub(super) fn is_quit_requested(&self) -> bool {
        self.lock().quit_requested
    }

    pub(super) fn push_event(&self, event: NativeEvent) {
        let mut inner = self.lock();
        if inner.quit_requested || inner.finished {
            return;
        }
        inner.events.push_back(event);
        self.wake.notify_all();
    }

    pub(super) fn push_resize(&self, width: i32, height: i32) {
        if width <= 0 || height <= 0 {
            return;
        }
        let mut inner = self.lock();
        let changed = inner.content_px != Some((width, height));
        inner.content_px = Some((width, height));
        if changed && !inner.quit_requested && !inner.finished {
            inner.events.push_back(NativeEvent::Resize);
            self.wake.notify_all();
        }
    }

    pub(super) fn request_tick(&self) {
        let mut inner = self.lock();
        if inner.quit_requested || inner.finished {
            return;
        }
        inner.tick_pending = true;
        self.wake.notify_all();
    }

    pub(super) fn request_quit(&self) {
        let mut inner = self.lock();
        inner.quit_requested = true;
        inner.active_progress.clear();
        inner.progress_cancelled.clear();
        self.wake.notify_all();
    }

    pub(super) fn mark_finished(&self) {
        let mut inner = self.lock();
        inner.finished = true;
        inner.active_progress.clear();
        inner.progress_cancelled.clear();
        self.wake.notify_all();
    }

    pub(super) fn register_progress(&self, progress_id: u64) -> bool {
        let mut inner = self.lock();
        if progress_id == 0 || inner.quit_requested || inner.finished {
            return false;
        }
        inner.active_progress.insert(progress_id);
        true
    }

    pub(super) fn mark_progress_cancelled(&self, progress_id: u64) -> bool {
        let mut inner = self.lock();
        if progress_id == 0 || inner.quit_requested || inner.finished
                || !inner.active_progress.contains(&progress_id) {
            return false;
        }
        inner.progress_cancelled.insert(progress_id);
        self.wake.notify_all();
        true
    }

    pub(super) fn progress_is_cancelled(&self, progress_id: u64) -> bool {
        self.lock().progress_cancelled.contains(&progress_id)
    }

    pub(super) fn close_progress(&self, progress_id: u64) -> bool {
        let mut inner = self.lock();
        inner.active_progress.remove(&progress_id);
        inner.progress_cancelled.remove(&progress_id)
    }

    pub(super) fn begin_dialog_request(&self, request_id: u64) -> bool {
        let mut inner = self.lock();
        if inner.quit_requested || inner.finished {
            return false;
        }
        inner.active_dialog_requests.insert(request_id);
        true
    }

    pub(super) fn complete_dialog_request(
        &self,
        request_id: u64,
        response: DialogResponse,
    ) -> bool {
        let mut inner = self.lock();
        if inner.quit_requested
            || inner.finished
            || !inner.active_dialog_requests.contains(&request_id)
            || inner.dialog_responses.contains_key(&request_id)
        {
            return false;
        }
        inner.dialog_responses.insert(request_id, response);
        self.wake.notify_all();
        true
    }

    pub(super) fn cancel_dialog_request(&self, request_id: u64) {
        let mut inner = self.lock();
        inner.active_dialog_requests.remove(&request_id);
        inner.dialog_responses.remove(&request_id);
    }

    pub(super) fn wait_dialog_response(&self, request_id: u64) -> Option<DialogResponse> {
        let mut inner = self.lock();
        loop {
            if let Some(response) = inner.dialog_responses.remove(&request_id) {
                inner.active_dialog_requests.remove(&request_id);
                return Some(response);
            }
            if inner.quit_requested || inner.finished {
                inner.active_dialog_requests.remove(&request_id);
                return None;
            }
            inner = self.wake.wait(inner).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// Block the Rust core thread until there is a wake tick, a queued event,
    /// or a quit request. A spurious wake-up simply loops.
    pub(super) fn wait_batch(&self) -> EventBatch {
        let mut inner = self.lock();
        loop {
            if inner.quit_requested {
                return EventBatch {
                    quit: true,
                    tick: false,
                    events: Vec::new(),
                };
            }
            if inner.tick_pending || !inner.events.is_empty() {
                let tick = std::mem::replace(&mut inner.tick_pending, false);
                let events: Vec<NativeEvent> = inner.events.drain(..).collect();
                return EventBatch {
                    quit: false,
                    tick,
                    events,
                };
            }
            inner = self.wake.wait(inner).unwrap_or_else(|e| e.into_inner());
        }
    }
}

/// One Android Activity/NativeUi host and the Rust core session bound to it.
///
/// `ui` is a JNI global reference kept alive until the owning backend and the
/// registry entry are gone, so a late callback/thread can never target a newer
/// Activity through process-global lookup.
pub(super) struct HostRuntime {
    vm: JavaVM,
    ui: GlobalRef,
    pub(super) density: f32,
    pub(super) theme: crate::theme::Theme,
    pub(super) shared: Arc<SharedState>,
    pub(super) session: u64,
    pub(super) snapshot: bool,
    /// Cached native SizeHint/MinSizeHint measurements per widget handle.
    /// Android's measureViewPx ignores the query kind, so both hints share one
    /// UI-thread roundtrip; entries are dropped when size-affecting content or
    /// state changes. Without this, every layout pass across a dialog did a
    /// blocking JNI roundtrip per widget on every keystroke.
    measure_cache: Mutex<HashMap<u64, (i32, i32)>>,
}

impl HostRuntime {
    fn jni_call<R>(
        &self,
        f: impl FnOnce(&mut JNIEnv, &JObject<'static>) -> jni::errors::Result<R>,
    ) -> Result<R, String> {
        let mut env = self
            .vm
            .attach_current_thread_permanently()
            .map_err(|e| format!("JNI attach failed: {e}"))?;
        // Every call runs inside a local reference frame: the Rust core thread
        // is attached permanently and lives for the whole run, so local JNI
        // references must be released after each operation instead of
        // accumulating until the thread detaches. All returned values are
        // primitives or owned Rust strings.
        let result = env.with_local_frame(16, |env| f(env, self.ui.as_obj()));
        match result {
            Ok(value) => Ok(value),
            Err(err) => Err(take_java_exception(&mut env, err)),
        }
    }

    pub(super) fn invalidate_measure(&self, handle: u64) {
        if let Ok(mut cache) = self.measure_cache.lock() {
            cache.remove(&handle);
        }
    }

    pub(super) fn create_view(
        &self,
        handle: u64,
        parent: Option<u64>,
        kind: i32,
    ) -> Result<(), String> {
        self.jni_call(|env, ui| {
            env.call_method(
                ui,
                "createView",
                "(JJI)V",
                &[
                    JValue::Long(handle as jlong),
                    JValue::Long(parent.unwrap_or(0) as jlong),
                    JValue::Int(kind as jint),
                ],
            )?
            .v()
        })
    }

    pub(super) fn set_geometry_px(
        &self,
        handle: u64,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    ) -> Result<(), String> {
        self.jni_call(|env, ui| {
            env.call_method(
                ui,
                "setGeometryPx",
                "(JIIII)V",
                &[
                    JValue::Long(handle as jlong),
                    JValue::Int(x),
                    JValue::Int(y),
                    JValue::Int(width),
                    JValue::Int(height),
                ],
            )?
            .v()
        })
    }

    pub(super) fn set_text(&self, handle: u64, text: &str) -> Result<(), String> {
        self.jni_call(|env, ui| {
            let value = env.new_string(text)?;
            let arg: JValue = (&value).into();
            env.call_method(
                ui,
                "setText",
                "(JLjava/lang/String;)V",
                &[JValue::Long(handle as jlong), arg],
            )?
            .v()
        })
    }

    pub(super) fn set_visible(&self, handle: u64, visible: bool) -> Result<(), String> {
        self.jni_call(|env, ui| {
            env.call_method(
                ui,
                "setVisible",
                "(JZ)V",
                &[JValue::Long(handle as jlong), JValue::Bool(visible as u8)],
            )?
            .v()
        })
    }

    pub(super) fn set_enabled(&self, handle: u64, enabled: bool) -> Result<(), String> {
        self.jni_call(|env, ui| {
            env.call_method(
                ui,
                "setEnabled",
                "(JZ)V",
                &[JValue::Long(handle as jlong), JValue::Bool(enabled as u8)],
            )?
            .v()
        })
    }

    fn set_rgb_color(
        &self,
        method: &str,
        handle: u64,
        r: u8,
        g: u8,
        b: u8,
        inherit: bool,
    ) -> Result<(), String> {
        self.jni_call(|env, ui| {
            env.call_method(
                ui,
                method,
                "(JIIIZ)V",
                &[
                    JValue::Long(handle as jlong),
                    JValue::Int(r as jint),
                    JValue::Int(g as jint),
                    JValue::Int(b as jint),
                    JValue::Bool(inherit as u8),
                ],
            )?
            .v()
        })
    }

    pub(super) fn set_text_color_rgb(
        &self,
        handle: u64,
        r: u8,
        g: u8,
        b: u8,
        inherit: bool,
    ) -> Result<(), String> {
        self.set_rgb_color("setTextColorRgb", handle, r, g, b, inherit)
    }

    pub(super) fn set_background_rgb(
        &self,
        handle: u64,
        r: u8,
        g: u8,
        b: u8,
        inherit: bool,
    ) -> Result<(), String> {
        self.set_rgb_color("setBackgroundRgb", handle, r, g, b, inherit)
    }

    pub(super) fn set_window_title(&self, handle: u64, title: &str) -> Result<(), String> {
        self.jni_call(|env, ui| {
            let value = env.new_string(title)?;
            let arg: JValue = (&value).into();
            env.call_method(
                ui,
                "setWindowTitle",
                "(JLjava/lang/String;)V",
                &[JValue::Long(handle as jlong), arg],
            )?
            .v()
        })
    }

    pub(super) fn set_dialog_requested_size(
        &self,
        handle: u64,
        width_px: i32,
        height_px: i32,
    ) -> Result<(i32, i32), String> {
        let packed = self.jni_call(|env, ui| {
            env.call_method(
                ui,
                "setDialogRequestedSize",
                "(JII)J",
                &[
                    JValue::Long(handle as jlong),
                    JValue::Int(width_px),
                    JValue::Int(height_px),
                ],
            )?
            .j()
        })?;
        Ok(unpack_size(packed))
    }

    pub(super) fn show_dialog(&self, handle: u64) -> Result<(i32, i32), String> {
        let packed = self.jni_call(|env, ui| {
            env.call_method(
                ui,
                "showDialog",
                "(J)J",
                &[JValue::Long(handle as jlong)],
            )?
            .j()
        })?;
        Ok(unpack_size(packed))
    }

    pub(super) fn dismiss_dialog(&self, handle: u64) -> Result<(), String> {
        self.jni_call(|env, ui| {
            env.call_method(
                ui,
                "dismissDialog",
                "(J)V",
                &[JValue::Long(handle as jlong)],
            )?
            .v()
        })
    }

    pub(super) fn measure_view_px(&self, handle: u64, what: i32) -> Result<(i32, i32), String> {
        if let Ok(cache) = self.measure_cache.lock() {
            if let Some(&size) = cache.get(&handle) {
                return Ok(size);
            }
        }
        let packed = self.jni_call(|env, ui| {
            env.call_method(
                ui,
                "measureViewPx",
                "(JI)J",
                &[JValue::Long(handle as jlong), JValue::Int(what as jint)],
            )?
            .j()
        })?;
        let size = unpack_size(packed);
        if let Ok(mut cache) = self.measure_cache.lock() {
            cache.insert(handle, size);
        }
        Ok(size)
    }

    pub(super) fn destroy_views(&self, handles: &[u64]) -> Result<(), String> {
        if handles.is_empty() {
            return Ok(());
        }
        let ids: Vec<jlong> = handles.iter().map(|handle| *handle as jlong).collect();
        self.jni_call(|env, ui| {
            let array = env.new_long_array(ids.len() as i32)?;
            env.set_long_array_region(&array, 0, &ids)?;
            let object: JObject = array.into();
            env.call_method(ui, "destroyViews", "([J)V", &[JValue::Object(&object)])?
                .v()
        })
    }

    pub(super) fn notify_ready(&self) -> Result<(), String> {
        self.jni_call(|env, ui| env.call_method(ui, "notifyReady", "()V", &[])?.v())
    }

    pub(super) fn finish_host(&self) -> Result<(), String> {
        self.jni_call(|env, ui| env.call_method(ui, "finishHost", "()V", &[])?.v())
    }

    pub(super) fn open_url(&self, url: &str) {
        let result = self.jni_call(|env, ui| {
            let value = env.new_string(url)?;
            let arg: JValue = (&value).into();
            env.call_method(ui, "openUrl", "(Ljava/lang/String;)V", &[arg])?
                .v()
        });
        if let Err(err) = result {
            support::log_warn(&format!("openUrl failed: {err}"));
        }
    }

    pub(super) fn set_clipboard_text(&self, text: &str) {
        let result = self.jni_call(|env, ui| {
            let value = env.new_string(text)?;
            let arg: JValue = (&value).into();
            env.call_method(ui, "setClipboardText", "(Ljava/lang/String;)V", &[arg])?
                .v()
        });
        if let Err(err) = result {
            support::log_warn(&format!("setClipboardText failed: {err}"));
        }
    }

    pub(super) fn get_clipboard_text(&self) -> Option<String> {
        match self.jni_call(|env, ui| {
            let value = env.call_method(ui, "getClipboardText", "()Ljava/lang/String;", &[])?;
            let object = value.l()?;
            if object.is_null() {
                return Ok(None);
            }
            let string = JString::from(object);
            let text = env.get_string(&string)?;
            Ok(Some(String::from(text)))
        }) {
            Ok(text) => text,
            Err(err) => {
                support::log_warn(&format!("getClipboardText failed: {err}"));
                None
            }
        }
    }

    pub(super) fn set_placeholder(&self, handle: u64, text: &str) -> Result<(), String> {
        self.jni_call(|env, ui| {
            let value = env.new_string(text)?;
            let arg: JValue = (&value).into();
            env.call_method(
                ui,
                "setPlaceholder",
                "(JLjava/lang/String;)V",
                &[JValue::Long(handle as jlong), arg],
            )?
            .v()
        })
    }

    pub(super) fn set_password(&self, handle: u64, password: bool) -> Result<(), String> {
        self.jni_call(|env, ui| {
            env.call_method(
                ui,
                "setPassword",
                "(JZ)V",
                &[JValue::Long(handle as jlong), JValue::Bool(password as u8)],
            )?
            .v()
        })
    }

    pub(super) fn set_sel_range(
        &self,
        handle: u64,
        mode: i32,
        start: i32,
        end: i32,
    ) -> Result<(), String> {
        self.jni_call(|env, ui| {
            env.call_method(
                ui,
                "setSelRange",
                "(JIII)V",
                &[
                    JValue::Long(handle as jlong),
                    JValue::Int(mode),
                    JValue::Int(start),
                    JValue::Int(end),
                ],
            )?
            .v()
        })
    }

    pub(super) fn set_checked(&self, handle: u64, checked: bool) -> Result<(), String> {
        self.jni_call(|env, ui| {
            env.call_method(
                ui,
                "setChecked",
                "(JZ)V",
                &[JValue::Long(handle as jlong), JValue::Bool(checked as u8)],
            )?
            .v()
        })
    }

    pub(super) fn set_options(&self, handle: u64, options: &[String]) -> Result<(), String> {
        self.jni_call(|env, ui| {
            let array =
                env.new_object_array(options.len() as i32, "java/lang/String", JObject::null())?;
            for (index, option) in options.iter().enumerate() {
                let value = env.new_string(option)?;
                env.set_object_array_element(&array, index as i32, &value)?;
            }
            let array_obj: JObject = array.into();
            env.call_method(
                ui,
                "setOptions",
                "(J[Ljava/lang/String;)V",
                &[JValue::Long(handle as jlong), JValue::Object(&array_obj)],
            )?
            .v()
        })
    }

    pub(super) fn set_selection(&self, handle: u64, indices: &[usize]) -> Result<(), String> {
        self.jni_call(|env, ui| {
            let values: Vec<jint> = indices
                .iter()
                .map(|index| (*index).min(i32::MAX as usize) as i32)
                .collect();
            let array = env.new_int_array(values.len() as i32)?;
            if !values.is_empty() {
                env.set_int_array_region(&array, 0, &values)?;
            }
            let array_obj: JObject = array.into();
            env.call_method(
                ui,
                "setSelection",
                "(J[I)V",
                &[JValue::Long(handle as jlong), JValue::Object(&array_obj)],
            )?
            .v()
        })
    }

    fn call_rows_method(
        &self,
        method: &str,
        handle: u64,
        rows: &[Vec<String>],
    ) -> Result<(), String> {
        self.jni_call(|env, ui| {
            let outer = env.new_object_array(
                rows.len() as i32,
                "[Ljava/lang/String;",
                JObject::null(),
            )?;
            for (row_index, row) in rows.iter().enumerate() {
                let inner = env.new_object_array(
                    row.len() as i32,
                    "java/lang/String",
                    JObject::null(),
                )?;
                for (cell_index, cell) in row.iter().enumerate() {
                    let value = env.new_string(cell)?;
                    env.set_object_array_element(
                        &inner,
                        cell_index as i32,
                        &value,
                    )?;
                    env.delete_local_ref(value)?;
                }
                let inner_obj: JObject = inner.into();
                env.set_object_array_element(
                    &outer,
                    row_index as i32,
                    &inner_obj,
                )?;
                env.delete_local_ref(inner_obj)?;
            }
            let outer_obj: JObject = outer.into();
            env.call_method(
                ui,
                method,
                "(J[[Ljava/lang/String;)V",
                &[JValue::Long(handle as jlong), JValue::Object(&outer_obj)],
            )?
            .v()
        })
    }

    pub(super) fn set_rows(&self, handle: u64, rows: &[Vec<String>]) -> Result<(), String> {
        self.call_rows_method("setRows", handle, rows)
    }

    pub(super) fn set_columns(&self, handle: u64, columns: &[Vec<String>]) -> Result<(), String> {
        self.call_rows_method("setColumns", handle, columns)
    }

    pub(super) fn set_grid_prop(
        &self,
        handle: u64,
        prop: i32,
        flag: bool,
        value: i32,
    ) -> Result<(), String> {
        self.jni_call(|env, ui| {
            env.call_method(
                ui,
                "setGridProp",
                "(JIZI)V",
                &[
                    JValue::Long(handle as jlong),
                    JValue::Int(prop),
                    JValue::Bool(flag as u8),
                    JValue::Int(value),
                ],
            )?
            .v()
        })
    }

    pub(super) fn set_table_cell(
        &self,
        table: u64,
        child: u64,
        row: i32,
        column: i32,
    ) -> Result<(), String> {
        self.jni_call(|env, ui| {
            env.call_method(
                ui,
                "setTableCell",
                "(JJII)V",
                &[
                    JValue::Long(table as jlong),
                    JValue::Long(child as jlong),
                    JValue::Int(row),
                    JValue::Int(column),
                ],
            )?
            .v()
        })
    }

    pub(super) fn set_cell_icons(
        &self,
        handle: u64,
        icons: &[(String, &'static [u8])],
    ) -> Result<(), String> {
        self.jni_call(|env, ui| {
            let names = env.new_object_array(
                icons.len() as i32,
                "java/lang/String",
                JObject::null(),
            )?;
            let data = env.new_object_array(
                icons.len() as i32,
                "[B",
                JObject::null(),
            )?;
            for (index, (name, bytes)) in icons.iter().enumerate() {
                let name_obj = env.new_string(name)?;
                env.set_object_array_element(&names, index as i32, &name_obj)?;
                env.delete_local_ref(name_obj)?;
                let byte_arr = env.byte_array_from_slice(bytes)?;
                let byte_obj: JObject = byte_arr.into();
                env.set_object_array_element(&data, index as i32, &byte_obj)?;
                env.delete_local_ref(byte_obj)?;
            }
            let names_obj: JObject = names.into();
            let data_obj: JObject = data.into();
            env.call_method(
                ui,
                "setCellIcons",
                "(J[Ljava/lang/String;[[B)V",
                &[
                    JValue::Long(handle as jlong),
                    JValue::Object(&names_obj),
                    JValue::Object(&data_obj),
                ],
            )?
            .v()
        })
    }

    fn call_shortcut_bindings(
        &self,
        method: &str,
        first_handle: u64,
        second_handle: Option<u64>,
        entries: &[(String, i32, String)],
    ) -> Result<(), String> {
        self.jni_call(|env, ui| {
            let keys_vec: Vec<String> = entries.iter().map(|(key, _, _)| key.clone()).collect();
            let actions_vec: Vec<String> =
                entries.iter().map(|(_, _, action)| action.clone()).collect();
            let keys = jni_string_array(env, &keys_vec)?;
            let actions = jni_string_array(env, &actions_vec)?;
            let mods_vec: Vec<jint> = entries.iter().map(|(_, mods, _)| *mods).collect();
            let mods_arr = env.new_int_array(mods_vec.len() as i32)?;
            if !mods_vec.is_empty() {
                env.set_int_array_region(&mods_arr, 0, &mods_vec)?;
            }
            let mods: JObject = mods_arr.into();
            match second_handle {
                Some(second) => env
                    .call_method(
                        ui,
                        method,
                        "(JJ[Ljava/lang/String;[I[Ljava/lang/String;)V",
                        &[
                            JValue::Long(first_handle as jlong),
                            JValue::Long(second as jlong),
                            JValue::Object(&keys),
                            JValue::Object(&mods),
                            JValue::Object(&actions),
                        ],
                    )?
                    .v(),
                None => env
                    .call_method(
                        ui,
                        method,
                        "(J[Ljava/lang/String;[I[Ljava/lang/String;)V",
                        &[
                            JValue::Long(first_handle as jlong),
                            JValue::Object(&keys),
                            JValue::Object(&mods),
                            JValue::Object(&actions),
                        ],
                    )?
                    .v(),
            }
        })
    }

    pub(super) fn set_window_shortcuts(
        &self,
        window_handle: u64,
        root_handle: u64,
        shortcuts: &[crate::shortcut::Shortcut],
    ) -> Result<(), String> {
        let entries: Vec<(String, i32, String)> = shortcuts
            .iter()
            .map(|shortcut| {
                (
                    super::chrome::key_wire(shortcut.key),
                    super::chrome::mods_bits(shortcut.mods),
                    shortcut.action.clone().unwrap_or_default(),
                )
            })
            .collect();
        self.call_shortcut_bindings(
            "setWindowShortcuts",
            window_handle,
            Some(root_handle),
            &entries,
        )
    }

    pub(super) fn set_toolbar_shortcuts(
        &self,
        window_handle: u64,
        root_handle: u64,
        shortcuts: &[super::chrome::ToolbarShortcut],
    ) -> Result<(), String> {
        let entries: Vec<(String, i32, String)> = shortcuts
            .iter()
            .map(|shortcut| {
                (
                    super::chrome::key_wire(shortcut.key),
                    super::chrome::mods_bits(shortcut.mods),
                    shortcut.action.clone(),
                )
            })
            .collect();
        self.call_shortcut_bindings(
            "setToolbarShortcuts",
            window_handle,
            Some(root_handle),
            &entries,
        )
    }

    pub(super) fn set_widget_shortcuts(
        &self,
        target_handle: u64,
        shortcuts: &[crate::shortcut::Shortcut],
    ) -> Result<(), String> {
        let entries: Vec<(String, i32, String)> = shortcuts
            .iter()
            .filter_map(|shortcut| {
                shortcut.action.as_ref().map(|action| {
                    (
                        super::chrome::key_wire(shortcut.key),
                        super::chrome::mods_bits(shortcut.mods),
                        action.clone(),
                    )
                })
            })
            .collect();
        self.call_shortcut_bindings("setWidgetShortcuts", target_handle, None, &entries)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn install_toolbar(
        &self,
        root_handle: u64,
        label: &str,
        bottom: bool,
        labels: &[String],
        actions: &[String],
        tooltips: &[String],
        separators: &[bool],
        enabled: &[bool],
        checked: &[bool],
        has_checked: &[bool],
        icons: &[Option<&'static [u8]>],
    ) -> Result<(), String> {
        self.jni_call(|env, ui| {
            let label_value = env.new_string(label)?;
            let label_obj: JObject = label_value.into();
            let labels_obj = jni_string_array(env, labels)?;
            let actions_obj = jni_string_array(env, actions)?;
            let tooltips_obj = jni_string_array(env, tooltips)?;
            let separators_obj = jni_boolean_array(env, separators)?;
            let enabled_obj = jni_boolean_array(env, enabled)?;
            let checked_obj = jni_boolean_array(env, checked)?;
            let has_checked_obj = jni_boolean_array(env, has_checked)?;
            let icon_array = env.new_object_array(
                icons.len() as i32,
                "[B",
                JObject::null(),
            )?;
            for (index, icon) in icons.iter().enumerate() {
                if let Some(bytes) = icon {
                    let arr = env.byte_array_from_slice(bytes)?;
                    let obj: JObject = arr.into();
                    env.set_object_array_element(&icon_array, index as i32, &obj)?;
                    env.delete_local_ref(obj)?;
                }
            }
            let icons_obj: JObject = icon_array.into();
            env.call_method(
                ui,
                "installToolbar",
                "(JLjava/lang/String;Z[Ljava/lang/String;[Ljava/lang/String;[Ljava/lang/String;[Z[Z[Z[Z[[B)V",
                &[
                    JValue::Long(root_handle as jlong),
                    JValue::Object(&label_obj),
                    JValue::Bool(bottom as u8),
                    JValue::Object(&labels_obj),
                    JValue::Object(&actions_obj),
                    JValue::Object(&tooltips_obj),
                    JValue::Object(&separators_obj),
                    JValue::Object(&enabled_obj),
                    JValue::Object(&checked_obj),
                    JValue::Object(&has_checked_obj),
                    JValue::Object(&icons_obj),
                ],
            )?
            .v()
        })
    }

    pub(super) fn remove_toolbar(&self) -> Result<(), String> {
        self.jni_call(|env, ui| env.call_method(ui, "removeToolbar", "()V", &[])?.v())
    }

    pub(super) fn show_msgbox_dialog(
        &self,
        request_id: u64,
        kind: i32,
        title: &str,
        message: &str,
    ) -> Result<(), String> {
        self.jni_call(|env, ui| {
            let title_value = env.new_string(title)?;
            let message_value = env.new_string(message)?;
            let title_obj: JObject = title_value.into();
            let message_obj: JObject = message_value.into();
            env.call_method(
                ui,
                "showMsgBox",
                "(JILjava/lang/String;Ljava/lang/String;)V",
                &[
                    JValue::Long(request_id as jlong),
                    JValue::Int(kind),
                    JValue::Object(&title_obj),
                    JValue::Object(&message_obj),
                ],
            )?
            .v()
        })
    }

    pub(super) fn show_confirm_dialog(
        &self,
        request_id: u64,
        title: &str,
        message: &str,
    ) -> Result<(), String> {
        self.jni_call(|env, ui| {
            let title_value = env.new_string(title)?;
            let message_value = env.new_string(message)?;
            let title_obj: JObject = title_value.into();
            let message_obj: JObject = message_value.into();
            env.call_method(
                ui,
                "showConfirm",
                "(JLjava/lang/String;Ljava/lang/String;)V",
                &[
                    JValue::Long(request_id as jlong),
                    JValue::Object(&title_obj),
                    JValue::Object(&message_obj),
                ],
            )?
            .v()
        })
    }

    pub(super) fn show_input_text_dialog(
        &self,
        request_id: u64,
        title: &str,
        label: &str,
        initial: &str,
        password: bool,
    ) -> Result<(), String> {
        self.jni_call(|env, ui| {
            let title_value = env.new_string(title)?;
            let label_value = env.new_string(label)?;
            let initial_value = env.new_string(initial)?;
            let title_obj: JObject = title_value.into();
            let label_obj: JObject = label_value.into();
            let initial_obj: JObject = initial_value.into();
            env.call_method(
                ui,
                "showInputText",
                "(JLjava/lang/String;Ljava/lang/String;Ljava/lang/String;Z)V",
                &[
                    JValue::Long(request_id as jlong),
                    JValue::Object(&title_obj),
                    JValue::Object(&label_obj),
                    JValue::Object(&initial_obj),
                    JValue::Bool(password as u8),
                ],
            )?
            .v()
        })
    }

    pub(super) fn show_input_int_dialog(
        &self,
        request_id: u64,
        title: &str,
        label: &str,
        initial: i64,
        min: i64,
        max: i64,
        step: i64,
    ) -> Result<(), String> {
        self.jni_call(|env, ui| {
            let title_value = env.new_string(title)?;
            let label_value = env.new_string(label)?;
            let title_obj: JObject = title_value.into();
            let label_obj: JObject = label_value.into();
            env.call_method(
                ui,
                "showInputInt",
                "(JLjava/lang/String;Ljava/lang/String;JJJJ)V",
                &[
                    JValue::Long(request_id as jlong),
                    JValue::Object(&title_obj),
                    JValue::Object(&label_obj),
                    JValue::Long(initial),
                    JValue::Long(min),
                    JValue::Long(max),
                    JValue::Long(step),
                ],
            )?
            .v()
        })
    }

    pub(super) fn show_input_double_dialog(
        &self,
        request_id: u64,
        title: &str,
        label: &str,
        initial: f64,
        min: f64,
        max: f64,
        decimals: i32,
    ) -> Result<(), String> {
        self.jni_call(|env, ui| {
            let title_value = env.new_string(title)?;
            let label_value = env.new_string(label)?;
            let title_obj: JObject = title_value.into();
            let label_obj: JObject = label_value.into();
            env.call_method(
                ui,
                "showInputDouble",
                "(JLjava/lang/String;Ljava/lang/String;DDDI)V",
                &[
                    JValue::Long(request_id as jlong),
                    JValue::Object(&title_obj),
                    JValue::Object(&label_obj),
                    JValue::Double(initial),
                    JValue::Double(min),
                    JValue::Double(max),
                    JValue::Int(decimals),
                ],
            )?
            .v()
        })
    }

    pub(super) fn show_input_item_dialog(
        &self,
        request_id: u64,
        title: &str,
        label: &str,
        items: &[String],
        current: usize,
        editable: bool,
    ) -> Result<(), String> {
        self.jni_call(|env, ui| {
            let title_value = env.new_string(title)?;
            let label_value = env.new_string(label)?;
            let title_obj: JObject = title_value.into();
            let label_obj: JObject = label_value.into();
            let array = env.new_object_array(
                items.len() as i32,
                "java/lang/String",
                JObject::null(),
            )?;
            for (index, item) in items.iter().enumerate() {
                let value = env.new_string(item)?;
                env.set_object_array_element(&array, index as i32, &value)?;
                env.delete_local_ref(value)?;
            }
            let items_obj: JObject = array.into();
            env.call_method(
                ui,
                "showInputItem",
                "(JLjava/lang/String;Ljava/lang/String;[Ljava/lang/String;IZ)V",
                &[
                    JValue::Long(request_id as jlong),
                    JValue::Object(&title_obj),
                    JValue::Object(&label_obj),
                    JValue::Object(&items_obj),
                    JValue::Int(current.min(i32::MAX as usize) as i32),
                    JValue::Bool(editable as u8),
                ],
            )?
            .v()
        })
    }

    pub(super) fn show_context_menu_dialog(
        &self,
        request_id: u64,
        labels: &[String],
        enabled: &[bool],
        original_indices: &[usize],
    ) -> Result<(), String> {
        self.jni_call(|env, ui| {
            let mask = env.new_object_array(
                labels.len() as i32,
                "java/lang/String",
                JObject::null(),
            )?;
            for (index, label) in labels.iter().enumerate() {
                let value = env.new_string(label)?;
                env.set_object_array_element(&mask, index as i32, &value)?;
                env.delete_local_ref(value)?;
            }
            let labels_obj: JObject = mask.into();
            let enabled_bools: Vec<jboolean> =
                enabled.iter().map(|flag| *flag as jboolean).collect();
            let enabled_arr = env.new_boolean_array(enabled_bools.len() as i32)?;
            if !enabled_bools.is_empty() {
                env.set_boolean_array_region(&enabled_arr, 0, &enabled_bools)?;
            }
            let enabled_obj: JObject = enabled_arr.into();
            let originals: Vec<jint> = original_indices
                .iter()
                .map(|idx| (*idx).min(i32::MAX as usize) as jint)
                .collect();
            let original_arr = env.new_int_array(originals.len() as i32)?;
            if !originals.is_empty() {
                env.set_int_array_region(&original_arr, 0, &originals)?;
            }
            let original_obj: JObject = original_arr.into();
            env.call_method(
                ui,
                "showContextMenuDialog",
                "(J[Ljava/lang/String;[Z[I)V",
                &[
                    JValue::Long(request_id as jlong),
                    JValue::Object(&labels_obj),
                    JValue::Object(&enabled_obj),
                    JValue::Object(&original_obj),
                ],
            )?
            .v()
        })
    }

    pub(super) fn show_color_dialog(
        &self,
        request_id: u64,
        initial_kind: i32,
        initial_rgb: i32,
    ) -> Result<(), String> {
        self.jni_call(|env, ui| {
            env.call_method(
                ui,
                "showColorDialog",
                "(JII)V",
                &[
                    JValue::Long(request_id as jlong),
                    JValue::Int(initial_kind),
                    JValue::Int(initial_rgb),
                ],
            )?
            .v()
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn show_font_dialog(
        &self,
        request_id: u64,
        family: &str,
        point_size: i32,
        bold: bool,
        italic: bool,
        underline: bool,
        strikeout: bool,
    ) -> Result<(), String> {
        self.jni_call(|env, ui| {
            let family_value = env.new_string(family)?;
            let family_obj: JObject = family_value.into();
            env.call_method(
                ui,
                "showFontDialog",
                "(JLjava/lang/String;IZZZZ)V",
                &[
                    JValue::Long(request_id as jlong),
                    JValue::Object(&family_obj),
                    JValue::Int(point_size),
                    JValue::Bool(bold as u8),
                    JValue::Bool(italic as u8),
                    JValue::Bool(underline as u8),
                    JValue::Bool(strikeout as u8),
                ],
            )?
            .v()
        })
    }

    fn call_file_dialog(
        &self,
        method: &str,
        request_id: u64,
        title: &str,
        filter: Option<&str>,
    ) -> Result<(), String> {
        self.jni_call(|env, ui| {
            let title_value = env.new_string(title)?;
            let title_obj: JObject = title_value.into();
            match filter {
                Some(filter) => {
                    let filter_value = env.new_string(filter)?;
                    let filter_obj: JObject = filter_value.into();
                    env.call_method(
                        ui,
                        method,
                        "(JLjava/lang/String;Ljava/lang/String;)V",
                        &[
                            JValue::Long(request_id as jlong),
                            JValue::Object(&title_obj),
                            JValue::Object(&filter_obj),
                        ],
                    )?
                    .v()
                }
                None => env
                    .call_method(
                        ui,
                        method,
                        "(JLjava/lang/String;)V",
                        &[
                            JValue::Long(request_id as jlong),
                            JValue::Object(&title_obj),
                        ],
                    )?
                    .v(),
            }
        })
    }

    pub(super) fn open_file_dialog(
        &self,
        request_id: u64,
        title: &str,
        filter: &str,
    ) -> Result<(), String> {
        self.call_file_dialog("openFileDialog", request_id, title, Some(filter))
    }

    pub(super) fn save_file_dialog(
        &self,
        request_id: u64,
        title: &str,
        filter: &str,
    ) -> Result<(), String> {
        self.call_file_dialog("saveFileDialog", request_id, title, Some(filter))
    }

    pub(super) fn pick_directory_dialog(
        &self,
        request_id: u64,
        title: &str,
    ) -> Result<(), String> {
        self.call_file_dialog("pickDirectoryDialog", request_id, title, None)
    }

    pub(super) fn open_progress_dialog(
        &self,
        id: u64,
        title: &str,
        label: &str,
        min: i64,
        max: i64,
        cancelable: bool,
    ) -> Result<bool, String> {
        let value = self.jni_call(|env, ui| {
            let title_value = env.new_string(title)?;
            let label_value = env.new_string(label)?;
            let title_obj: JObject = title_value.into();
            let label_obj: JObject = label_value.into();
            env.call_method(
                ui,
                "openProgressDialog",
                "(JLjava/lang/String;Ljava/lang/String;JJZ)Z",
                &[
                    JValue::Long(id as jlong),
                    JValue::Object(&title_obj),
                    JValue::Object(&label_obj),
                    JValue::Long(min),
                    JValue::Long(max),
                    JValue::Bool(cancelable as u8),
                ],
            )?
            .z()
        })?;
        Ok(value)
    }

    pub(super) fn set_progress_dialog_value(
        &self,
        id: u64,
        value: i64,
        label: &str,
    ) -> Result<(), String> {
        self.jni_call(|env, ui| {
            let label_value = env.new_string(label)?;
            let label_obj: JObject = label_value.into();
            env.call_method(
                ui,
                "setProgressDialogValue",
                "(JJLjava/lang/String;)V",
                &[
                    JValue::Long(id as jlong),
                    JValue::Long(value),
                    JValue::Object(&label_obj),
                ],
            )?
            .v()
        })
    }

    pub(super) fn close_progress_dialog(&self, id: u64) -> Result<bool, String> {
        let value = self.jni_call(|env, ui| {
            env.call_method(
                ui,
                "closeProgressDialog",
                "(J)Z",
                &[JValue::Long(id as jlong)],
            )?
            .z()
        })?;
        Ok(value)
    }

    pub(super) fn set_min(&self, handle: u64, value: f64, is_float: bool) -> Result<(), String> {
        self.call_number_method("setMin", handle, value, is_float)
    }

    pub(super) fn set_max(&self, handle: u64, value: f64, is_float: bool) -> Result<(), String> {
        self.call_number_method("setMax", handle, value, is_float)
    }

    pub(super) fn set_value(&self, handle: u64, value: f64, is_float: bool) -> Result<(), String> {
        self.call_number_method("setValue", handle, value, is_float)
    }

    pub(super) fn set_progress(
        &self,
        handle: u64,
        value: f64,
        is_float: bool,
    ) -> Result<(), String> {
        self.call_number_method("setProgress", handle, value, is_float)
    }

    fn call_number_method(
        &self,
        method: &str,
        handle: u64,
        value: f64,
        is_float: bool,
    ) -> Result<(), String> {
        self.jni_call(|env, ui| {
            env.call_method(
                ui,
                method,
                "(JDZ)V",
                &[
                    JValue::Long(handle as jlong),
                    JValue::Double(value),
                    JValue::Bool(is_float as u8),
                ],
            )?
            .v()
        })
    }

    pub(super) fn set_decimals(&self, handle: u64, decimals: i32) -> Result<(), String> {
        self.jni_call(|env, ui| {
            env.call_method(
                ui,
                "setDecimals",
                "(JI)V",
                &[JValue::Long(handle as jlong), JValue::Int(decimals)],
            )?
            .v()
        })
    }

    pub(super) fn set_text_visible(&self, handle: u64, visible: bool) -> Result<(), String> {
        self.jni_call(|env, ui| {
            env.call_method(
                ui,
                "setTextVisible",
                "(JZ)V",
                &[JValue::Long(handle as jlong), JValue::Bool(visible as u8)],
            )?
            .v()
        })
    }

    pub(super) fn set_icon(&self, handle: u64, bytes: &[u8]) -> Result<(), String> {
        self.jni_call(|env, ui| {
            let data_obj: JObject = if bytes.is_empty() {
                JObject::null()
            } else {
                let array = env.byte_array_from_slice(bytes)?;
                array.into()
            };
            env.call_method(
                ui,
                "setIcon",
                "(J[B)V",
                &[JValue::Long(handle as jlong), JValue::Object(&data_obj)],
            )?
            .v()
        })
    }

    pub(super) fn set_image(
        &self,
        handle: u64,
        source: &str,
        bytes: Option<&[u8]>,
    ) -> Result<(), String> {
        self.jni_call(|env, ui| {
            let source_value = env.new_string(source)?;
            let data_obj: JObject = match bytes {
                Some(bytes) if !bytes.is_empty() => {
                    let array = env.byte_array_from_slice(bytes)?;
                    array.into()
                }
                _ => JObject::null(),
            };
            let source_obj: JObject = source_value.into();
            env.call_method(
                ui,
                "setImage",
                "(JLjava/lang/String;[B)V",
                &[
                    JValue::Long(handle as jlong),
                    JValue::Object(&source_obj),
                    JValue::Object(&data_obj),
                ],
            )?
            .v()
        })
    }

    pub(super) fn set_icon_size(&self, handle: u64, size_dp: i32) -> Result<(), String> {
        self.jni_call(|env, ui| {
            env.call_method(
                ui,
                "setIconSize",
                "(JI)V",
                &[JValue::Long(handle as jlong), JValue::Int(size_dp)],
            )?
            .v()
        })
    }

    pub(super) fn set_flat(&self, handle: u64, flat: bool) -> Result<(), String> {
        self.jni_call(|env, ui| {
            env.call_method(
                ui,
                "setFlat",
                "(JZ)V",
                &[JValue::Long(handle as jlong), JValue::Bool(flat as u8)],
            )?
            .v()
        })
    }

    pub(super) fn set_down(&self, handle: u64, down: bool) -> Result<(), String> {
        self.jni_call(|env, ui| {
            env.call_method(
                ui,
                "setDown",
                "(JZ)V",
                &[JValue::Long(handle as jlong), JValue::Bool(down as u8)],
            )?
            .v()
        })
    }

    pub(super) fn set_align(&self, handle: u64, align: &str) -> Result<(), String> {
        self.jni_call(|env, ui| {
            let value = env.new_string(align)?;
            let arg: JValue = (&value).into();
            env.call_method(
                ui,
                "setAlign",
                "(JLjava/lang/String;)V",
                &[JValue::Long(handle as jlong), arg],
            )?
            .v()
        })
    }

    pub(super) fn set_tooltip(&self, handle: u64, text: &str) -> Result<(), String> {
        self.jni_call(|env, ui| {
            let value = env.new_string(text)?;
            let arg: JValue = (&value).into();
            env.call_method(
                ui,
                "setTooltip",
                "(JLjava/lang/String;)V",
                &[JValue::Long(handle as jlong), arg],
            )?
            .v()
        })
    }

    pub(super) fn set_focus(&self, handle: u64, focused: bool) -> Result<(), String> {
        self.jni_call(|env, ui| {
            env.call_method(
                ui,
                "setFocus",
                "(JZ)V",
                &[JValue::Long(handle as jlong), JValue::Bool(focused as u8)],
            )?
            .v()
        })
    }

    pub(super) fn set_orientation(&self, handle: u64, horizontal: bool) -> Result<(), String> {
        self.jni_call(|env, ui| {
            env.call_method(
                ui,
                "setOrientation",
                "(JZ)V",
                &[
                    JValue::Long(handle as jlong),
                    JValue::Bool(horizontal as u8),
                ],
            )?
            .v()
        })
    }

    pub(super) fn set_page_step(&self, handle: u64, page: i64) -> Result<(), String> {
        self.jni_call(|env, ui| {
            env.call_method(
                ui,
                "setPageStep",
                "(JJ)V",
                &[JValue::Long(handle as jlong), JValue::Long(page as jlong)],
            )?
            .v()
        })
    }

    pub(super) fn set_selected_index(&self, handle: u64, index: i32) -> Result<(), String> {
        self.jni_call(|env, ui| {
            env.call_method(
                ui,
                "setSelectedIndex",
                "(JI)V",
                &[JValue::Long(handle as jlong), JValue::Int(index as jint)],
            )?
            .v()
        })
    }

    pub(super) fn set_canvas(
        &self,
        handle: u64,
        width: i32,
        height: i32,
        data: &[u8],
    ) -> Result<(), String> {
        self.jni_call(|env, ui| {
            let array = env.byte_array_from_slice(data)?;
            let data_obj: JObject = array.into();
            env.call_method(
                ui,
                "setCanvas",
                "(JII[B)V",
                &[
                    JValue::Long(handle as jlong),
                    JValue::Int(width as jint),
                    JValue::Int(height as jint),
                    JValue::Object(&data_obj),
                ],
            )?
            .v()
        })
    }

    pub(super) fn measure_text_px(
        &self,
        family: &str,
        size_sp: f32,
        bold: bool,
        italic: bool,
        underline: bool,
        text: &str,
    ) -> Result<(i32, i32), String> {
        let packed = self.jni_call(|env, ui| {
            let family_value = env.new_string(family)?;
            let text_value = env.new_string(text)?;
            let family_obj: JObject = family_value.into();
            let text_obj: JObject = text_value.into();
            env.call_method(
                ui,
                "measureTextPx",
                "(Ljava/lang/String;FZZZLjava/lang/String;)J",
                &[
                    JValue::Object(&family_obj),
                    JValue::Float(size_sp),
                    JValue::Bool(bold as u8),
                    JValue::Bool(italic as u8),
                    JValue::Bool(underline as u8),
                    JValue::Object(&text_obj),
                ],
            )?
            .j()
        })?;
        Ok(unpack_size(packed))
    }

    pub(super) fn font_metrics_px(
        &self,
        family: &str,
        size_sp: f32,
        bold: bool,
        italic: bool,
        underline: bool,
    ) -> Result<(i32, i32, i32), String> {
        let packed = self.jni_call(|env, ui| {
            let family_value = env.new_string(family)?;
            let family_obj: JObject = family_value.into();
            env.call_method(
                ui,
                "fontMetricsPx",
                "(Ljava/lang/String;FZZZ)J",
                &[
                    JValue::Object(&family_obj),
                    JValue::Float(size_sp),
                    JValue::Bool(bold as u8),
                    JValue::Bool(italic as u8),
                    JValue::Bool(underline as u8),
                ],
            )?
            .j()
        })?;
        Ok(unpack_font_metrics(packed))
    }

    pub(super) fn measure_button_px(&self, text: &str, flat: bool) -> Result<(i32, i32), String> {
        let packed = self.jni_call(|env, ui| {
            let text_value = env.new_string(text)?;
            let text_obj: JObject = text_value.into();
            env.call_method(
                ui,
                "measureButtonPx",
                "(Ljava/lang/String;Z)J",
                &[JValue::Object(&text_obj), JValue::Bool(flat as u8)],
            )?
            .j()
        })?;
        Ok(unpack_size(packed))
    }
}

fn unpack_font_metrics(packed: jlong) -> (i32, i32, i32) {
    let bits = packed as u64;
    (
        ((bits >> 42) & ((1 << 21) - 1)) as i32,
        ((bits >> 21) & ((1 << 21) - 1)) as i32,
        (bits & ((1 << 21) - 1)) as i32,
    )
}

struct HostRegistry {
    current: u64,
    runtimes: HashMap<u64, Arc<HostRuntime>>,
}

static REGISTRY: Mutex<Option<HostRegistry>> = Mutex::new(None);
static NEXT_SESSION: AtomicU64 = AtomicU64::new(1);

thread_local! {
    /// Session id of the Android host that owns the current Rust core thread.
    static CORE_SESSION: Cell<u64> = const { Cell::new(0) };
}

fn with_registry<R>(f: impl FnOnce(&mut HostRegistry) -> R) -> R {
    let mut slot = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
    let registry = slot.get_or_insert_with(|| HostRegistry {
        current: 0,
        runtimes: HashMap::new(),
    });
    f(registry)
}

pub(super) fn set_core_session(session: u64) {
    CORE_SESSION.with(|slot| slot.set(session));
}

pub(super) fn current_core_session() -> u64 {
    CORE_SESSION.with(Cell::get)
}

/// The runtime bound to a specific session (used by a core thread that asked
/// for its own session, even if a newer Activity has already replaced current).
pub(super) fn runtime_for_session(session: u64) -> Option<Arc<HostRuntime>> {
    if session == 0 {
        return None;
    }
    with_registry(|registry| registry.runtimes.get(&session).cloned())
}

/// Runtime for a Java callback only when `session` is still the active host.
/// Callbacks from stale/replaced Activities are ignored.
fn active_runtime_for_callback(session: u64) -> Option<Arc<HostRuntime>> {
    if session == 0 {
        return None;
    }
    with_registry(|registry| {
        if registry.current == session {
            registry.runtimes.get(&session).cloned()
        } else {
            None
        }
    })
}

/// Host bound to the current Rust core thread (for `rsfusion::open_url`, which
/// has no explicit backend argument).
pub(super) fn current_core_host() -> Option<Arc<HostRuntime>> {
    runtime_for_session(current_core_session())
}

fn take_java_exception(env: &mut JNIEnv, err: jni::errors::Error) -> String {
    let mut message = format!("JNI call failed: {err}");
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_describe();
        let _ = env.exception_clear();
        message.push_str(" (Java exception cleared; see logcat)");
    }
    message
}

fn jni_string_array<'local>(
    env: &mut JNIEnv<'local>,
    values: &[String],
) -> jni::errors::Result<JObject<'local>> {
    let array = env.new_object_array(values.len() as i32, "java/lang/String", JObject::null())?;
    for (index, value) in values.iter().enumerate() {
        let string = env.new_string(value)?;
        env.set_object_array_element(&array, index as i32, &string)?;
        env.delete_local_ref(string)?;
    }
    Ok(array.into())
}

fn jni_boolean_array<'local>(
    env: &mut JNIEnv<'local>,
    values: &[bool],
) -> jni::errors::Result<JObject<'local>> {
    let bools: Vec<jboolean> = values.iter().map(|flag| *flag as jboolean).collect();
    let array = env.new_boolean_array(bools.len() as i32)?;
    if !bools.is_empty() {
        env.set_boolean_array_region(&array, 0, &bools)?;
    }
    Ok(array.into())
}

fn unpack_size(packed: jlong) -> (i32, i32) {
    let bits = packed as u64;
    ((bits >> 32) as u32 as i32, bits as u32 as i32)
}

/// Initialize the bridge from the harness's fixed `nativeStart` entry point.
/// Runs on the Java UI thread (inside the JNI native method call). Returns the
/// fresh session id the harness passes to its core thread and Java callbacks.
pub(super) fn init(env: &mut JNIEnv, activity_ui: &JObject) -> Result<u64, String> {
    let vm = env
        .get_java_vm()
        .map_err(|e| format!("get_java_vm failed: {e}"))?;

    let density_value = match env.call_method(activity_ui, "getDensity", "()F", &[]) {
        Ok(value) => value
            .f()
            .map_err(|e| format!("getDensity returned wrong type: {e}"))?,
        Err(err) => return Err(take_java_exception(env, err)),
    };
    let density = if density_value > 0.0 {
        density_value
    } else {
        1.0
    };

    let content_packed = match env.call_method(activity_ui, "getContentSizePx", "()J", &[]) {
        Ok(value) => value
            .j()
            .map_err(|e| format!("getContentSizePx returned wrong type: {e}"))?,
        Err(err) => return Err(take_java_exception(env, err)),
    };
    let (content_w, content_h) = unpack_size(content_packed);
    let content_px = (content_w > 0 && content_h > 0).then_some((content_w, content_h));

    let theme_snapshot =
        match env.call_method(activity_ui, "getThemeSnapshot", "()Ljava/lang/String;", &[]) {
            Ok(value) => {
                let object = value
                    .l()
                    .map_err(|e| format!("getThemeSnapshot returned wrong type: {e}"))?;
                if object.is_null() {
                    String::new()
                } else {
                    let string = JString::from(object);
                    let text = env
                        .get_string(&string)
                        .map_err(|e| format!("getThemeSnapshot read failed: {e}"))?;
                    String::from(text)
                }
            }
            Err(err) => return Err(take_java_exception(env, err)),
        };
    let theme = match support::parse_theme_snapshot(&theme_snapshot) {
        Some((theme, _scaled_density)) => theme,
        None => {
            support::log_warn("could not parse Android theme snapshot; using light fallback");
            crate::theme::Theme::light()
        }
    };

    let snapshot = match env.call_method(activity_ui, "isSnapshotMode", "()Z", &[]) {
        Ok(value) => value
            .z()
            .map_err(|e| format!("isSnapshotMode returned wrong type: {e}"))?,
        Err(err) => return Err(take_java_exception(env, err)),
    };

    let session = NEXT_SESSION.fetch_add(1, Ordering::SeqCst);
    match env.call_method(
        activity_ui,
        "setSessionId",
        "(J)V",
        &[JValue::Long(session as jlong)],
    ) {
        Ok(value) => {
            value
                .v()
                .map_err(|e| format!("setSessionId returned wrong type: {e}"))?;
        }
        Err(err) => return Err(take_java_exception(env, err)),
    }

    let ui = match env.new_global_ref(activity_ui) {
        Ok(reference) => reference,
        Err(err) => return Err(take_java_exception(env, err)),
    };

    let runtime = Arc::new(HostRuntime {
        vm,
        ui,
        density,
        theme,
        shared: Arc::new(SharedState::new(content_px)),
        session,
        snapshot,
        measure_cache: Mutex::new(HashMap::new()),
    });
    let previous = with_registry(|registry| {
        let previous = if registry.current != 0 {
            registry.runtimes.get(&registry.current).cloned()
        } else {
            None
        };
        registry.runtimes.insert(session, Arc::clone(&runtime));
        registry.current = session;
        previous
    });
    if let Some(previous) = previous {
        if previous.session != session {
            support::log_warn(&format!(
                "Android host re-initialized: session {session} replaces {}; requesting previous core stop",
                previous.session
            ));
            // Do not wait for the old core on the Java UI thread here: it may
            // be blocked in a UI task (which the Looper needs to run). Session
            // ownership isolates the old backend; it observes the quit flag
            // and tears down its own runtime when it exits.
            previous.shared.request_quit();
        }
    }
    support::log_info(&format!(
        "bridge initialized session={session} density={density} dark={} content={content_px:?}",
        runtime.theme.dark
    ));
    Ok(session)
}

/// Remove one session's registry entry. Called by backend teardown after it has
/// already asked Java to finish its own host; clears `current` only when this
/// session still owns it, so an older backend can never disturb a newer host.
pub(super) fn remove_session(session: u64) {
    if session == 0 {
        return;
    }
    with_registry(|registry| {
        registry.runtimes.remove(&session);
        if registry.current == session {
            registry.current = 0;
        }
    });
}

/// Final cleanup for a core session (idempotent; used by the harness even when
/// the example panicked before constructing a backend). Schedules Java host
/// teardown/finish, marks the shared queue finished, and releases the runtime
/// (including its `GlobalRef`).
pub(super) fn finish_session(session: u64) {
    if session == 0 {
        return;
    }
    let runtime = with_registry(|registry| {
        let runtime = registry.runtimes.remove(&session);
        if registry.current == session {
            registry.current = 0;
        }
        runtime
    });
    if let Some(runtime) = runtime {
        runtime.shared.mark_finished();
        if let Err(err) = runtime.finish_host() {
            support::log_warn(&format!("finishHost during session teardown failed: {err}"));
        }
        // `runtime` (and its GlobalRef) drops here on the core thread, which is
        // attached to the JVM.
    }
}

// ---- Java -> Rust callbacks (called on the Java UI thread, non-blocking) ----

pub(super) fn handle_click(session: u64, handle: u64) {
    if let Some(host) = active_runtime_for_callback(session) {
        host.shared.push_event(NativeEvent::Click(handle));
    }
}

pub(super) fn handle_content_resized(session: u64, width: i32, height: i32) {
    if let Some(host) = active_runtime_for_callback(session) {
        host.shared.push_resize(width, height);
    }
}

pub(super) fn request_quit_from_java(session: u64) {
    if let Some(host) = active_runtime_for_callback(session) {
        host.shared.request_quit();
    }
}

pub(super) fn current_theme() -> crate::theme::Theme {
    current_core_host()
        .map(|host| host.theme.clone())
        .unwrap_or_else(crate::theme::Theme::light)
}

fn parse_selection_text(text: Option<&str>) -> Vec<usize> {
    text.unwrap_or("")
        .split(',')
        .filter_map(|part| part.trim().parse::<usize>().ok())
        .collect()
}

fn mouse_button(code: i32) -> crate::input::MouseButton {
    match code {
        1 => crate::input::MouseButton::Right,
        2 => crate::input::MouseButton::Middle,
        3 => crate::input::MouseButton::Other,
        _ => crate::input::MouseButton::Left,
    }
}

fn decode_key_id(id: i32) -> Option<crate::shortcut::Key> {
    use crate::shortcut::Key;
    Some(match id {
        0 => Key::Enter,
        1 => Key::Tab,
        2 => Key::Backspace,
        3 => Key::Delete,
        4 => Key::Escape,
        5 => Key::Left,
        6 => Key::Right,
        7 => Key::Up,
        8 => Key::Down,
        9 => Key::Home,
        10 => Key::End,
        11 => Key::PageUp,
        12 => Key::PageDown,
        13 => Key::Insert,
        14 => Key::F1,
        15 => Key::F2,
        16 => Key::F3,
        17 => Key::F4,
        18 => Key::F5,
        19 => Key::F6,
        20 => Key::F7,
        21 => Key::F8,
        22 => Key::F9,
        23 => Key::F10,
        24 => Key::F11,
        25 => Key::F12,
        n if n >= 1000 => Key::Char(char::from_u32((n - 1000) as u32)?),
        _ => return None,
    })
}

fn input_modifiers(bits: i64) -> crate::input::InputModifiers {
    crate::input::InputModifiers {
        ctrl: bits & 1 != 0,
        shift: bits & 2 != 0,
        alt: bits & 4 != 0,
        meta: bits & 8 != 0,
    }
}

fn parse_wheel(text: Option<&str>, x: i32, y: i32) -> crate::input::InputEvent {
    let mut delta_x = 0i32;
    let mut delta_y = 0i32;
    if let Some(text) = text {
        let mut parts = text.split(',');
        delta_x = parts
            .next()
            .and_then(|part| part.trim().parse::<i32>().ok())
            .unwrap_or(0);
        delta_y = parts
            .next()
            .and_then(|part| part.trim().parse::<i32>().ok())
            .unwrap_or(0);
    }
    crate::input::InputEvent::Wheel {
        x,
        y,
        delta_x,
        delta_y,
    }
}

pub(super) fn handle_event(
    session: u64,
    handle: u64,
    code: i32,
    int_arg: i32,
    long_arg: i64,
    double_arg: f64,
    text: Option<String>,
) {
    let Some(host) = active_runtime_for_callback(session) else {
        return;
    };
    let event = match code {
        1 => NativeEvent::Click(handle),
        2 => NativeEvent::TextChanged(handle, text.unwrap_or_default()),
        3 => NativeEvent::SelectionChanged(handle, parse_selection_text(text.as_deref())),
        4 => NativeEvent::CheckToggled(handle, int_arg != 0),
        5 => NativeEvent::ValueChanged(handle, long_arg),
        6 => NativeEvent::ValueChangedFloat(handle, double_arg),
        7 => NativeEvent::TabChanged(handle, int_arg.max(0) as usize),
        8 => NativeEvent::RowClicked(handle, int_arg.max(0) as usize),
        9 => NativeEvent::RowDoubleClicked(handle, int_arg.max(0) as usize),
        10 => NativeEvent::RowRightClicked(handle, int_arg.max(0) as usize),
        11 => NativeEvent::HeaderClicked(handle, int_arg.max(0) as usize),
        12 => NativeEvent::Input(
            handle,
            crate::input::InputEvent::MouseDown {
                x: int_arg,
                y: long_arg as i32,
                button: mouse_button(double_arg.round() as i32),
            },
        ),
        13 => NativeEvent::Input(
            handle,
            crate::input::InputEvent::MouseUp {
                x: int_arg,
                y: long_arg as i32,
                button: mouse_button(double_arg.round() as i32),
            },
        ),
        14 => NativeEvent::Input(
            handle,
            crate::input::InputEvent::MouseMove {
                x: int_arg,
                y: long_arg as i32,
            },
        ),
        15 => NativeEvent::Input(handle, crate::input::InputEvent::MouseEnter),
        16 => NativeEvent::Input(handle, crate::input::InputEvent::MouseLeave),
        17 => NativeEvent::Input(
            handle,
            parse_wheel(text.as_deref(), int_arg, long_arg as i32),
        ),
        18 => {
            let Some(key) = decode_key_id(int_arg) else {
                support::log_warn(&format!("unknown Android input key id {int_arg}"));
                return;
            };
            let modifiers = input_modifiers(long_arg);
            let repeat = long_arg & 0x100 != 0;
            NativeEvent::Input(
                handle,
                crate::input::InputEvent::Key(crate::input::KeyEvent {
                    key,
                    modifiers,
                    text: text.unwrap_or_default(),
                    repeat,
                }),
            )
        }
        19 => NativeEvent::Input(
            handle,
            crate::input::InputEvent::Text(text.unwrap_or_default()),
        ),
        20 => NativeEvent::Input(
            handle,
            crate::input::InputEvent::Preedit {
                text: text.unwrap_or_default(),
                cursor: (int_arg >= 0).then_some(int_arg as usize),
            },
        ),
        21 => NativeEvent::Input(
            handle,
            crate::input::InputEvent::Focus(int_arg != 0),
        ),
        22 => NativeEvent::OpenUrl(text.unwrap_or_default()),
        23 => {
            let row = (int_arg >= 0).then_some(int_arg as usize);
            let (x, y) = match text.as_deref().and_then(|t| t.split_once(',')) {
                Some((x, y)) => (
                    x.trim().parse::<i32>().ok(),
                    y.trim().parse::<i32>().ok(),
                ),
                None => (None, None),
            };
            NativeEvent::ContextMenuRequest(handle, row, x, y)
        }
        24 => NativeEvent::WindowCancelled(handle),
        25 => NativeEvent::WindowResized(handle, int_arg, long_arg as i32),
        26 => NativeEvent::ShortcutTriggered(
            handle,
            int_arg != 0,
            text.unwrap_or_default(),
        ),
        other => {
            support::log_warn(&format!("unknown Android widget event code {other}"));
            return;
        }
    };
    host.shared.push_event(event);
}

pub(super) fn handle_dialog_result(
    session: u64,
    request_id: u64,
    code: i32,
    int_arg: i32,
    long_arg: i64,
    double_arg: f64,
    text: Option<String>,
) {
    let Some(host) = active_runtime_for_callback(session) else {
        return;
    };
    let response = DialogResponse {
        code,
        int_arg,
        long_arg,
        double_arg,
        text,
    };
    if !host.shared.complete_dialog_request(request_id, response) {
        support::log_warn(&format!(
            "ignored stale Android dialog response request={request_id}"
        ));
    }
}

pub(super) fn handle_progress_cancelled(session: u64, progress_id: u64) {
    let Some(host) = active_runtime_for_callback(session) else {
        return;
    };
    if !host.shared.mark_progress_cancelled(progress_id) {
        support::log_warn(&format!(
            "ignored stale Android progress cancellation id={progress_id}"
        ));
    }
}
