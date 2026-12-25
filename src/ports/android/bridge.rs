//! JNI bridge between the Rust Android port and the minimal Java runtime shell.
//!
//! Threading and lifetime rules:
//! - The Java UI thread owns every Android View. The Rust core thread runs on a
//!   dedicated thread and asks `AndroidHost` to execute Rust-defined UI tasks on
//!   the main Looper through a fixed `nativeOnEvent` callback. Synchronous tasks
//!   block the core thread until the UI thread has run them; posted tasks are
//!   fire-and-forget and stay FIFO ordered on the Looper.
//! - Java-to-Rust callbacks (widget events, focus, shortcuts, UI callbacks,
//!   content resizes) execute on the Java UI thread and never wait on the core
//!   thread. Widget events append to `SharedState`; UI-local callbacks and key
//!   matching run Rust logic directly on the UI thread.
//! - Window/widget logic and Android framework calls live in Rust via cached
//!   JNI class/method/field ids in `jni_support`; the Java shell only provides
//!   the activity, UI task/listener trampoline, generic canvas view and
//!   snapshot lifecycle.
//! - Ids passed from Java are backend-assigned handles, never Rust pointers.
//!   Every Android host run has a fresh session id; stale callbacks are ignored.

use jni::objects::{GlobalRef, JObject, JValue, JValueOwned};
use jni::sys::jlong;
use jni::{JNIEnv, JavaVM};
use std::cell::Cell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::OnceLock;
use std::sync::{Arc, Condvar, Mutex};

use super::android_api as api;
use super::jni_support::*;
pub(super) use super::runtime::ShortcutBinding;
use super::runtime::{DialogUiState, FocusTarget, UiRuntime};
use super::theme::AndroidTheme;
use super::support;

pub(super) const EVENT_UI_TASK: i32 = 100;
pub(super) const EVENT_UI_CALLBACK: i32 = 101;
pub(super) const EVENT_KEY: i32 = 102;
pub(super) const EVENT_ACTIVITY_RESULT: i32 = 103;
pub(super) const EVENT_DESTROY: i32 = 104;
pub(super) const EVENT_CLEAR_KEYS: i32 = 105;
pub(super) const EVENT_FOCUS_CHECK: i32 = 106;
pub(super) const EVENT_ACCESSIBILITY_STATE: i32 = 107;

pub(super) const EVENT_CLICKED: i32 = 1;
pub(super) const EVENT_TEXT_CHANGED: i32 = 2;
pub(super) const EVENT_SELECTION_CHANGED: i32 = 3;
pub(super) const EVENT_CHECK_TOGGLED: i32 = 4;
pub(super) const EVENT_VALUE_CHANGED: i32 = 5;
pub(super) const EVENT_VALUE_CHANGED_FLOAT: i32 = 6;
pub(super) const EVENT_TAB_CHANGED: i32 = 7;
pub(super) const EVENT_ROW_CLICKED: i32 = 8;
pub(super) const EVENT_ROW_DOUBLE_CLICKED: i32 = 9;
pub(super) const EVENT_ROW_RIGHT_CLICKED: i32 = 10;
pub(super) const EVENT_HEADER_CLICKED: i32 = 11;
pub(super) const EVENT_INPUT_MOUSE_DOWN: i32 = 12;
pub(super) const EVENT_INPUT_MOUSE_UP: i32 = 13;
pub(super) const EVENT_INPUT_MOUSE_MOVE: i32 = 14;
pub(super) const EVENT_INPUT_MOUSE_ENTER: i32 = 15;
pub(super) const EVENT_INPUT_MOUSE_LEAVE: i32 = 16;
pub(super) const EVENT_INPUT_WHEEL: i32 = 17;
pub(super) const EVENT_INPUT_KEY: i32 = 18;
pub(super) const EVENT_INPUT_TEXT: i32 = 19;
pub(super) const EVENT_INPUT_PREEDIT: i32 = 20;
pub(super) const EVENT_INPUT_FOCUS: i32 = 21;
pub(super) const EVENT_OPEN_URL: i32 = 22;
pub(super) const EVENT_CONTEXT_MENU_REQUEST: i32 = 23;
pub(super) const EVENT_WINDOW_CANCELLED: i32 = 24;
pub(super) const EVENT_WINDOW_RESIZED: i32 = 25;
pub(super) const EVENT_SHORTCUT_TRIGGERED: i32 = 26;
pub(super) const EVENT_FOCUS_CHANGED: i32 = 27;
pub(super) const EVENT_SLIDER_PROGRESS: i32 = 28;
pub(super) const EVENT_TOUCH: i32 = 29;
pub(super) const EVENT_EDITOR_ACTION: i32 = 30;
pub(super) const EVENT_COMBO_SELECTED: i32 = 31;
pub(super) const EVENT_GRID_SCROLL: i32 = 32;
pub(super) const EVENT_A11Y_ACTION: i32 = 33;
pub(super) const EVENT_CANVAS_FRAME_REJECTED: i32 = 34;
pub(super) const EVENT_CANVAS_FRAME_DRAWN: i32 = 35;

/// Events posted from the Java UI thread into the Rust core thread.
#[derive(Debug)]
pub(super) enum NativeEvent {
    Click(u64),
    TextChanged(u64, String),
    SelectionChanged(u64, Vec<usize>),
    CheckToggled(u64, bool),
    ValueChanged(u64, i64),
    ValueChangedFloat(u64, f64),
    SliderProgress(u64, i32, bool),
    ComboSelected(u64, usize),
    SpinNudge(u64, i32),
    FocusChanged(u64, bool),
    TabChanged(u64, usize),
    GridScroll(u64, i32, i32, f32, f32),
    RowClicked(u64, usize),
    RowDoubleClicked(u64, usize),
    RowRightClicked(u64, usize),
    HeaderClicked(u64, usize),
    ContextMenuRequest(u64, Option<usize>, Option<i32>, Option<i32>),
    WindowCancelled(u64),
    WindowResized(u64, i32, i32),
    ShortcutTriggered(u64, bool, String),
    Input(u64, crate::input::InputEvent),
    Touch(u64, i32, f64, f64, i64),
    GridAccessibility(u64, i32, i32),
    CanvasFrameRejected(u64, bool),
    CanvasFrameDrawn(u64),
    GridRetry(u64),
    EditorAction(u64, i32),
    OpenUrl(String),
    Resize,
    AccessibilityStateChanged(bool),
}

pub(super) struct EventBatch {
    pub(super) quit: bool,
    pub(super) tick: bool,
    pub(super) events: Vec<NativeEvent>,
}

/// Result posted back by a dialog. Responses are keyed by the Rust-assigned
/// request id and only accepted while that request is active.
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

/// Cross-thread control/event queue shared by the Rust backend, its waker
/// handles and the Java callbacks.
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

    pub(super) fn is_finished(&self) -> bool {
        self.lock().finished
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
            || !inner.active_progress.contains(&progress_id)
        {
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

type UiTask = Box<dyn FnOnce(&mut JNIEnv, &HostRuntime) + Send + 'static>;
type UiCallback =
    Arc<dyn Fn(&mut JNIEnv, &HostRuntime, i32, i64, f64, Option<String>) + Send + Sync + 'static>;

/// One Android Activity/AndroidHost runtime and the Rust core session bound to it.
pub(super) struct HostRuntime {
    pub(super) vm: JavaVM,
    pub(super) ui: GlobalRef,
    pub(super) activity: GlobalRef,
    pub(super) root: GlobalRef,
    pub(super) content: GlobalRef,
    pub(super) density: f32,
    pub(super) android_theme: AndroidTheme,
    pub(super) theme: crate::theme::Theme,
    pub(super) shared: Arc<SharedState>,
    pub(super) session: u64,
    pub(super) snapshot: bool,
    pub(super) ui_state: UiRuntime,
    pub(super) main_window_handle: AtomicU64,
    pub(super) double_tap_timeout_ms: i64,
    pub(super) long_press_timeout_ms: i64,
    pub(super) touch_slop_px: f32,
    pub(super) min_fling_velocity: f32,
    pub(super) max_fling_velocity: f32,
    pub(super) accessibility_active: AtomicBool,
    measure_cache: Mutex<HashMap<u64, (i32, i32)>>,
    ui_tasks: Mutex<HashMap<u64, UiTask>>,
    next_task_id: AtomicU64,
    callbacks: Mutex<HashMap<u64, UiCallback>>,
    next_callback_id: AtomicU64,
}

impl HostRuntime {
    pub(super) fn invalidate_measure(&self, handle: u64) {
        if let Ok(mut cache) = self.measure_cache.lock() {
            cache.remove(&handle);
        }
    }

    fn java_call_core<F, R>(&self, f: F) -> Result<R, String>
    where
        F: FnOnce(&mut JNIEnv, &JObject) -> Result<R, String>,
    {
        let mut env = match self.vm.get_env() {
            Ok(env) => env,
            Err(_) => self
                .vm
                .attach_current_thread_permanently()
                .map_err(|e| format!("JNI attach failed: {e}"))?,
        };
        let ui_obj = self.ui.as_obj();
        f(&mut env, ui_obj)
    }

    pub(super) fn run_ui_task_inline(
        &self,
        env: &mut JNIEnv,
        task_id: u64,
    ) {
        let task = {
            let mut tasks = self.ui_tasks.lock().unwrap_or_else(|e| e.into_inner());
            tasks.remove(&task_id)
        };
        if let Some(task) = task {
            local_frame(env, |env| {
                task(env, self);
            });
        } else {
            support::log_warn(&format!(
                "Android UI task {task_id} missing or already executed"
            ));
        }
    }

    pub(super) fn run_ui_task_from_event(
        &self,
        task_id: u64,
        env: Option<&mut JNIEnv>,
    ) {
        if let Some(env) = env {
            self.run_ui_task_inline(env, task_id);
            return;
        }
        match self.vm.get_env() {
            Ok(mut env) => self.run_ui_task_inline(&mut env, task_id),
            Err(err) => support::log_error(&format!(
                "get_env for UI task {task_id} failed: {err}"
            )),
        }
    }

    pub(super) fn invoke_ui_callback_from_event(
        &self,
        callback_id: u64,
        int_arg: i32,
        long_arg: i64,
        double_arg: f64,
        text: Option<String>,
        env: Option<&mut JNIEnv>,
    ) {
        let callback = {
            let callbacks = self.callbacks.lock().unwrap_or_else(|e| e.into_inner());
            callbacks.get(&callback_id).cloned()
        };
        let Some(callback) = callback else {
            support::log_warn(&format!("Android UI callback {callback_id} is missing"));
            return;
        };
        if let Some(env) = env {
            local_frame(env, |env| {
                callback(env, self, int_arg, long_arg, double_arg, text);
            });
            return;
        }
        match self.vm.get_env() {
            Ok(mut env) => {
                local_frame(&mut env, |env| {
                    callback(env, self, int_arg, long_arg, double_arg, text);
                });
            }
            Err(err) => support::log_error(&format!(
                "get_env for UI callback {callback_id} failed: {err}"
            )),
        }
    }

    /// Execute a Rust closure synchronously on the Java UI thread, returning
    /// its result. The core thread blocks while the UI thread runs the closure.
    pub(super) fn call_ui<R, F>(&self, f: F) -> Result<R, String>
    where
        R: Send + 'static,
        F: FnOnce(&mut JNIEnv, &HostRuntime) -> Result<R, String> + Send + 'static,
    {
        let slot = Arc::new(Mutex::new(None::<Result<R, String>>));
        let task_slot = Arc::clone(&slot);
        let task_id = self.next_task_id.fetch_add(1, Ordering::SeqCst).max(1);
        let task: UiTask = Box::new(move |env, host| {
            let result = catch_unwind(AssertUnwindSafe(|| f(env, host)))
                .unwrap_or_else(|_| Err("Android UI task panicked".to_string()));
            *task_slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(result);
        });
        {
            let mut tasks = self.ui_tasks.lock().unwrap_or_else(|e| e.into_inner());
            tasks.insert(task_id, task);
        }
        let call_result = self.java_call_core(|env, ui| {
            let result = call_method(
                env,
                ui,
                "dev/rsfusion/android/host/AndroidHost",
                "runTask",
                "(J)V",
                &[JValue::Long(task_id as jlong)],
            )?;
            ret_void(result)
        });
        if let Err(err) = &call_result {
            let mut tasks = self.ui_tasks.lock().unwrap_or_else(|e| e.into_inner());
            tasks.remove(&task_id);
            return Err(err.clone());
        }
        let result = slot.lock().unwrap_or_else(|e| e.into_inner()).take();
        match result {
            Some(result) => result,
            None => Err(format!("Android UI task {task_id} did not execute")),
        }
    }

    /// Queue a Rust closure on the Java UI thread without waiting.
    pub(super) fn post_ui<F>(&self, f: F) -> Result<(), String>
    where
        F: FnOnce(&mut JNIEnv, &HostRuntime) -> Result<(), String> + Send + 'static,
    {
        let task_id = self.next_task_id.fetch_add(1, Ordering::SeqCst).max(1);
        let task: UiTask = Box::new(move |env, host| {
            let result = catch_unwind(AssertUnwindSafe(|| f(env, host)))
                .unwrap_or_else(|_| Err("Android UI task panicked".to_string()));
            if let Err(err) = result {
                support::log_error(&format!("Android UI task {task_id} failed: {err}"));
            }
        });
        {
            let mut tasks = self.ui_tasks.lock().unwrap_or_else(|e| e.into_inner());
            tasks.insert(task_id, task);
        }
        let call_result = self.java_call_core(|env, ui| {
            let result = call_method(
                env,
                ui,
                "dev/rsfusion/android/host/AndroidHost",
                "postTask",
                "(J)V",
                &[JValue::Long(task_id as jlong)],
            )?;
            ret_void(result)
        });
        if let Err(err) = call_result {
            let mut tasks = self.ui_tasks.lock().unwrap_or_else(|e| e.into_inner());
            tasks.remove(&task_id);
            return Err(err);
        }
        Ok(())
    }

    pub(super) fn post_ui_delayed<F>(&self, delay_ms: i64, f: F) -> Result<(), String>
    where
        F: FnOnce(&mut JNIEnv, &HostRuntime) -> Result<(), String> + Send + 'static,
    {
        let task_id = self.next_task_id.fetch_add(1, Ordering::SeqCst).max(1);
        let task: UiTask = Box::new(move |env, host| {
            let result = catch_unwind(AssertUnwindSafe(|| f(env, host)))
                .unwrap_or_else(|_| Err("Android UI task panicked".to_string()));
            if let Err(err) = result {
                support::log_error(&format!("Android UI delayed task {task_id} failed: {err}"));
            }
        });
        {
            let mut tasks = self.ui_tasks.lock().unwrap_or_else(|e| e.into_inner());
            tasks.insert(task_id, task);
        }
        let call_result = self.java_call_core(|env, ui| {
            let posted = call_method(
                env,
                ui,
                "dev/rsfusion/android/host/AndroidHost",
                "postDelayedTask",
                "(JJ)Z",
                &[JValue::Long(task_id as jlong), JValue::Long(delay_ms as jlong)],
            )
            .and_then(ret_bool)?;
            if posted {
                Ok(())
            } else {
                Err("Java Looper rejected delayed UI task".to_string())
            }
        });
        if let Err(err) = call_result {
            let mut tasks = self.ui_tasks.lock().unwrap_or_else(|e| e.into_inner());
            tasks.remove(&task_id);
            return Err(err);
        }
        Ok(())
    }

    pub(super) fn register_callback<F>(&self, f: F) -> u64
    where
        F: Fn(&mut JNIEnv, &HostRuntime, i32, i64, f64, Option<String>) + Send + Sync + 'static,
    {
        let id = self.next_callback_id.fetch_add(1, Ordering::SeqCst).max(1);
        let mut callbacks = self.callbacks.lock().unwrap_or_else(|e| e.into_inner());
        callbacks.insert(id, Arc::new(f));
        id
    }

    pub(super) fn unregister_callback(&self, id: u64) {
        let mut callbacks = self.callbacks.lock().unwrap_or_else(|e| e.into_inner());
        callbacks.remove(&id);
    }

    pub(super) fn view_ref(&self, handle: u64) -> Option<GlobalRef> {
        let views = self.ui_state.views.lock().unwrap_or_else(|e| e.into_inner());
        views.get(&handle).map(|entry| entry.view.clone())
    }

    pub(super) fn request_focus_check(&self, env: &mut JNIEnv) {
        if let Err(err) = call_method(
            env,
            self.ui.as_obj(),
            "dev/rsfusion/android/host/AndroidHost",
            "requestEnsureFocusedVisible",
            "()V",
            &[],
        ) {
            support::log_warn(&format!("requestEnsureFocusedVisible failed: {err}"));
        }
    }

    pub(super) fn notify_ready(&self) -> Result<(), String> {
        self.java_call_core(|env, ui| {
            let result = call_method(
                env,
                ui,
                "dev/rsfusion/android/host/AndroidHost",
                "notifyReady",
                "()V",
                &[],
            )?;
            ret_void(result)
        })
    }

    pub(super) fn finish_host(&self) -> Result<(), String> {
        // If teardown runs on the Java UI thread itself (for example
        // nativeStart's core-thread spawn failure path), posting a UI task and
        // waiting would deadlock the Looper. Run teardown directly on that
        // thread instead.
        let on_ui_thread = self
            .java_call_core(|env, _ui| {
                call_static_method(
                    env,
                    "dev/rsfusion/android/host/AndroidHost",
                    "isUiThread",
                    "()Z",
                    &[],
                )
                .and_then(ret_bool)
            })
            .unwrap_or(false);
        if on_ui_thread {
            return self.java_call_core(|env, ui| {
                self.dismiss_all_dialogs(env);
                let result = call_method(
                    env,
                    ui,
                    "dev/rsfusion/android/host/AndroidHost",
                    "finishHost",
                    "()V",
                    &[],
                )?;
                ret_void(result)
            });
        }
        let ui_result = self.call_ui(|env, host| {
            host.dismiss_all_dialogs(env);
            // Let Java finish the Activity and clear the content hierarchy.
            let result = call_method(
                env,
                host.ui.as_obj(),
                "dev/rsfusion/android/host/AndroidHost",
                "finishHost",
                "()V",
                &[],
            )?;
            ret_void(result)?;
            Ok(())
        });
        if ui_result.is_ok() {
            return ui_result;
        }
        // The task trampoline may already be unavailable during early
        // teardown. AndroidHost.finishHost is idempotent and posts itself to
        // the UI thread when called off-thread, so invoke it directly.
        let fallback = self.java_call_core(|env, ui| {
            let result = call_method(
                env,
                ui,
                "dev/rsfusion/android/host/AndroidHost",
                "finishHost",
                "()V",
                &[],
            )?;
            ret_void(result)
        });
        match (ui_result, fallback) {
            (Err(err), Ok(())) => {
                support::log_warn(&format!(
                    "finishHost UI task failed ({err}); direct finishHost succeeded"
                ));
                Ok(())
            }
            (_, Err(fallback_err)) => Err(fallback_err),
            (Ok(()), _) => Ok(()),
        }
    }

    pub(super) fn dismiss_all_dialogs(&self, env: &mut JNIEnv) {
        super::widgets::toolbar::teardown(env, self);
        let dialogs: Vec<GlobalRef> = {
            let mut active = self
                .ui_state
                .active_dialogs
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            active.drain().map(|(_, dialog)| dialog).collect()
        };
        for dialog in dialogs {
            let _ = call_method(
                env,
                &dialog,
                "android/app/Dialog",
                "dismiss",
                "()V",
                &[],
            );
        }
        let custom: Vec<DialogUiState> = {
            let mut windows = self
                .ui_state
                .dialog_windows
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            windows.drain().map(|(_, state)| state).collect()
        };
        for state in custom {
            let _ = call_method(
                env,
                &state.dialog,
                "android/app/Dialog",
                "dismiss",
                "()V",
                &[],
            );
            if state.layout_callback_id != 0 {
                self.unregister_callback(state.layout_callback_id);
            }
            if state.cancel_callback_id != 0 {
                self.unregister_callback(state.cancel_callback_id);
            }
            if state.insets_callback_id != 0 {
                self.unregister_callback(state.insets_callback_id);
            }
        }
        self.ui_state
            .shortcuts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .consumed
            .clear();
    }

    pub(super) fn set_dialog_requested_size(
        &self,
        handle: u64,
        width_px: i32,
        height_px: i32,
    ) -> Result<(i32, i32), String> {
        super::widgets::window::set_dialog_requested_size(self, handle, width_px, height_px)
    }

    pub(super) fn show_dialog(&self, handle: u64) -> Result<(i32, i32), String> {
        super::widgets::window::show_dialog(self, handle)
    }

    pub(super) fn dismiss_dialog(&self, handle: u64) -> Result<(), String> {
        super::widgets::window::dismiss_dialog(self, handle)
    }

    pub(super) fn set_geometry_px(
        &self,
        handle: u64,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    ) -> Result<(), String> {
        self.post_ui(move |env, host| {
            if let Some(view) = host.view_ref(handle) {
                super::android_api::set_geometry_in_parent(
                    env,
                    &view,
                    x,
                    y,
                    width.max(0),
                    height.max(0),
                )?;
                if focus_within(host, handle)
                    || has_pending_focus(host, handle)
                    || pending_focus_within(host, handle)
                {
                    host.request_focus_check(env);
                }
            }
            Ok(())
        })
    }

    pub(super) fn set_canvas(
        &self,
        handle: u64,
        width: i32,
        height: i32,
        data: Vec<u8>,
    ) -> Result<(), String> {
        self.set_canvas_method(handle, width, height, data, "setCanvas")
    }

    pub(super) fn set_canvas_px(
        &self,
        handle: u64,
        width: i32,
        height: i32,
        data: Vec<u8>,
    ) -> Result<(), String> {
        let Some(view) = self.view_ref(handle) else {
            return Err(format!("canvas view {handle} missing"));
        };
        self.java_call_core(|env, ui| {
            let posted = local_frame(env, |env| -> Result<bool, String> {
                let array = byte_array(env, &data)?;
                ret_bool(call_method(
                    env,
                    ui,
                    "dev/rsfusion/android/host/AndroidHost",
                    "postCanvasFrame",
                    "(Ldev/rsfusion/android/host/NativeCanvasView;II[B)Z",
                    &[
                        JValue::Object(view.as_obj()),
                        JValue::Int(width),
                        JValue::Int(height),
                        JValue::Object(&array),
                    ],
                )?)
            })?;
            if posted {
                Ok(())
            } else {
                Err("AndroidHost rejected canvas frame post".to_string())
            }
        })
    }

    fn set_canvas_method(
        &self,
        handle: u64,
        width: i32,
        height: i32,
        data: Vec<u8>,
        method: &'static str,
    ) -> Result<(), String> {
        self.post_ui(move |env, host| {
            if let Some(view) = host.view_ref(handle) {
                let array = byte_array(env, &data)?;
                let result = call_method(
                    env,
                    &view,
                    "dev/rsfusion/android/host/NativeCanvasView",
                    method,
                    "(II[B)V",
                    &[
                        JValue::Int(width),
                        JValue::Int(height),
                        JValue::Object(&array),
                    ],
                )?;
                ret_void(result)?;
            }
            Ok(())
        })
    }

    pub(super) fn destroy_views(&self, handles: &[u64]) -> Result<(), String> {
        if handles.is_empty() {
            return Ok(());
        }
        let handles: Vec<u64> = handles.to_vec();
        self.call_ui(move |env, host| {
            let removed_set: HashSet<u64> = handles.iter().copied().collect();
            let focused = {
                let focus = host.ui_state.focus.lock().unwrap_or_else(|e| e.into_inner());
                focus.focused_handle
            };
            let target_snapshot: HashMap<u64, (u64, u64)> = {
                let targets = host
                    .ui_state
                    .focus_targets
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                targets
                    .iter()
                    .map(|(&id, entry)| (id, (entry.owner_handle, entry.window)))
                    .collect()
            };
            let (parent_map, window_map) = {
                let views = host.ui_state.views.lock().unwrap_or_else(|e| e.into_inner());
                let parents = views.iter().map(|(&h, e)| (h, e.parent)).collect::<HashMap<_, _>>();
                let windows = views.iter().map(|(&h, e)| (h, e.window)).collect::<HashMap<_, _>>();
                (parents, windows)
            };
            let belongs_to_removed = |mut handle: u64| -> bool {
                for _ in 0..512 {
                    if removed_set.contains(&handle) {
                        return true;
                    }
                    match parent_map.get(&handle).copied().flatten() {
                        Some(parent) if parent != 0 => handle = parent,
                        _ => return false,
                    }
                }
                false
            };
            let owner_of = |handler: u64| -> u64 {
                target_snapshot
                    .get(&handler)
                    .map(|&(owner, _)| owner)
                    .unwrap_or(handler)
            };
            let lost_focused = focused.and_then(|handler| {
                let owner = owner_of(handler);
                belongs_to_removed(owner).then_some((handler, owner))
            });
            let lost_window = lost_focused
                .and_then(|(handler, owner)| {
                    target_snapshot
                        .get(&handler)
                        .map(|&(_, window)| window)
                        .or_else(|| window_map.get(&owner).copied())
                })
                .or_else(|| handles.iter().find_map(|handle| window_map.get(handle).copied()));
            for handle in handles {
                let removed = {
                    let mut views = host
                        .ui_state
                        .views
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    views.remove(&handle)
                };
                if let Some(entry) = removed {
                    let _ = super::android_api::remove_from_parent(env, entry.view.as_obj());
                }
                host.ui_state
                    .rich_edits
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&handle);
                let tooltip_callback = host
                    .ui_state
                    .tooltip_callbacks
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&handle);
                if let Some(callback_id) = tooltip_callback {
                    host.unregister_callback(callback_id);
                }
            }
            {
                let mut targets = host
                    .ui_state
                    .focus_targets
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                targets.retain(|&id, entry| {
                    !removed_set.contains(&id) && !belongs_to_removed(entry.owner_handle)
                });
            }
            {
                let mut focus = host.ui_state.focus.lock().unwrap_or_else(|e| e.into_inner());
                focus.last_focused_by_window.retain(|_, target| {
                    let owner = owner_of(*target);
                    !removed_set.contains(target) && !belongs_to_removed(owner)
                });
                focus
                    .pending_focus
                    .retain(|handle, _| !belongs_to_removed(*handle));
                if let Some((lost, _)) = lost_focused {
                    if focus.focused_handle == Some(lost) {
                        focus.focused_handle = None;
                    }
                }
            }
            if lost_focused.is_some() {
                let restored = lost_window
                    .filter(|window| *window != 0)
                    .is_some_and(|window| restore_window_focus(env, host, window));
                if !restored {
                    if let Some(window) = lost_window {
                        if window == host.main_window_handle.load(Ordering::SeqCst) {
                            clear_focus_to_root(env, host);
                        } else {
                            host.request_focus_check(env);
                        }
                    } else {
                        host.request_focus_check(env);
                    }
                }
            }
            Ok(())
        })
    }

    pub(super) fn measure_view_px(&self, handle: u64, _what: i32) -> Result<(i32, i32), String> {
        if let Ok(cache) = self.measure_cache.lock() {
            if let Some(&size) = cache.get(&handle) {
                return Ok(size);
            }
        }
        let view = self
            .view_ref(handle)
            .ok_or_else(|| format!("measureViewPx: unknown handle {handle}"))?;
        let size = self.call_ui(move |env, host| {
            if env
                .is_same_object(&view, &host.content)
                .unwrap_or(false)
            {
                let width = ret_int(call_method(
                    env,
                    &view,
                    "android/view/View",
                    "getWidth",
                    "()I",
                    &[],
                )?)?;
                let height = ret_int(call_method(
                    env,
                    &view,
                    "android/view/View",
                    "getHeight",
                    "()I",
                    &[],
                )?)?;
                return Ok((width, height));
            }
            // MeasureSpec.makeMeasureSpec(0, UNSPECIFIED) == 0
            call_method(
                env,
                &view,
                "android/view/View",
                "measure",
                "(II)V",
                &[JValue::Int(0), JValue::Int(0)],
            )?;
            let width = ret_int(call_method(
                env,
                &view,
                "android/view/View",
                "getMeasuredWidth",
                "()I",
                &[],
            )?)?;
            let height = ret_int(call_method(
                env,
                &view,
                "android/view/View",
                "getMeasuredHeight",
                "()I",
                &[],
            )?)?;
            let _ = call_method(
                env,
                &view,
                "android/view/View",
                "requestLayout",
                "()V",
                &[],
            );
            Ok((width, height))
        })?;
        if let Ok(mut cache) = self.measure_cache.lock() {
            cache.insert(handle, size);
        }
        Ok(size)
    }
}

fn local_frame<R>(env: &mut JNIEnv, f: impl FnOnce(&mut JNIEnv) -> R) -> R {
    let pushed = env.push_local_frame(64).is_ok();
    let result = f(env);
    if pushed {
        unsafe {
            let _ = env.pop_local_frame(&JObject::null());
        }
    }
    result
}

struct HostRegistry {
    current: u64,
    runtimes: HashMap<u64, Arc<HostRuntime>>,
}

static REGISTRY: Mutex<Option<HostRegistry>> = Mutex::new(None);
static NEXT_SESSION: AtomicU64 = AtomicU64::new(1);

thread_local! {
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

pub(super) fn runtime_for_session(session: u64) -> Option<Arc<HostRuntime>> {
    if session == 0 {
        return None;
    }
    with_registry(|registry| registry.runtimes.get(&session).cloned())
}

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

pub(super) fn current_core_host() -> Option<Arc<HostRuntime>> {
    runtime_for_session(current_core_session())
}

fn read_view_config(
    env: &mut JNIEnv,
    activity: &GlobalRef,
    density: f32,
) -> (i64, i64, f32, f32, f32) {
    let defaults = (
        300i64,
        400i64,
        (8.0f32 * density).max(1.0),
        50.0f32 * density,
        8000.0f32 * density,
    );
    let config = call_static_method(
        env,
        "android/view/ViewConfiguration",
        "get",
        "(Landroid/content/Context;)Landroid/view/ViewConfiguration;",
        &[JValue::Object(activity.as_obj())],
    )
    .and_then(ret_object);
    let Ok(config) = config else {
        return defaults;
    };
    if config.is_null() {
        return defaults;
    }
    let get_i = |env: &mut JNIEnv, name: &'static str, fallback: i64| -> i64 {
        call_method(env, &config, "android/view/ViewConfiguration", name, "()I", &[])
            .and_then(ret_int)
            .map(|v| v as i64)
            .unwrap_or(fallback)
    };
    (
        get_i(env, "getDoubleTapTimeout", defaults.0),
        get_i(env, "getLongPressTimeout", defaults.1),
        get_i(env, "getScaledTouchSlop", defaults.2.round() as i64) as f32,
        get_i(env, "getScaledMinimumFlingVelocity", defaults.3.round() as i64) as f32,
        get_i(env, "getScaledMaximumFlingVelocity", defaults.4.round() as i64) as f32,
    )
}

fn unpack_size(packed: jlong) -> (i32, i32) {
    let bits = packed as u64;
    ((bits >> 32) as u32 as i32, bits as u32 as i32)
}

/// Initialize the bridge from the harness's fixed `nativeStart` entry point.
/// Runs on the Java UI thread inside the native call.
pub(super) fn init(env: &mut JNIEnv, activity_ui: &JObject) -> Result<u64, String> {
    let vm = env
        .get_java_vm()
        .map_err(|e| format!("get_java_vm failed: {e}"))?;
    let host_class = "dev/rsfusion/android/host/AndroidHost";

    let activity = ret_object(call_method(
        env,
        activity_ui,
        host_class,
        "getActivity",
        "()Landroid/app/Activity;",
        &[],
    )?)?;
    let activity = global_ref(env, &activity)?;
    let root = ret_object(call_method(
        env,
        activity_ui,
        host_class,
        "getRootView",
        "()Landroid/widget/FrameLayout;",
        &[],
    )?)?;
    let root = global_ref(env, &root)?;
    let content = ret_object(call_method(
        env,
        activity_ui,
        host_class,
        "getContentView",
        "()Landroid/widget/FrameLayout;",
        &[],
    )?)?;
    let content = global_ref(env, &content)?;

    let android_theme = super::theme::resolve_theme(env, activity.as_obj())?;
    // Apply the resolved background to the root/content containers now that
    // the platform theme is known. Use initialBackground parity.
    let bg = android_theme.background;
    let _ = call_method(
        env,
        root.as_obj(),
        "android/view/View",
        "setBackgroundColor",
        "(I)V",
        &[JValue::Int(bg)],
    );
    let _ = call_method(
        env,
        content.as_obj(),
        "android/view/View",
        "setBackgroundColor",
        "(I)V",
        &[JValue::Int(bg)],
    );

    let content_packed = ret_long(call_method(
        env,
        activity_ui,
        host_class,
        "getContentSizePx",
        "()J",
        &[],
    )?)?;
    let (content_w, content_h) = unpack_size(content_packed);
    let content_px = (content_w > 0 && content_h > 0).then_some((content_w, content_h));

    let snapshot = ret_bool(call_method(
        env,
        activity_ui,
        host_class,
        "isSnapshotMode",
        "()Z",
        &[],
    )?)?;
    let accessibility_active = local_frame(env, |env| -> Result<bool, String> {
        ret_bool(call_method(
            env,
            activity_ui,
            host_class,
            "isAccessibilityActive",
            "()Z",
            &[],
        )?)
    })
    .unwrap_or(false);

    let session = NEXT_SESSION.fetch_add(1, Ordering::SeqCst);
    let result = call_method(
        env,
        activity_ui,
        host_class,
        "setSessionId",
        "(J)V",
        &[JValue::Long(session as jlong)],
    )?;
    ret_void(result)?;

    let ui = env
        .new_global_ref(activity_ui)
        .map_err(|err| format!("new_global_ref failed: {err}"))?;

    let (double_tap_timeout_ms, long_press_timeout_ms, touch_slop_px, min_fling_velocity, max_fling_velocity) =
        read_view_config(env, &activity, android_theme.density);
    let runtime = Arc::new(HostRuntime {
        vm,
        ui,
        activity,
        root,
        content,
        density: android_theme.density,
        theme: android_theme.theme.clone(),
        android_theme,
        shared: Arc::new(SharedState::new(content_px)),
        session,
        snapshot,
        ui_state: UiRuntime::new(),
        main_window_handle: AtomicU64::new(0),
        double_tap_timeout_ms,
        long_press_timeout_ms,
        touch_slop_px,
        min_fling_velocity,
        max_fling_velocity,
        accessibility_active: AtomicBool::new(accessibility_active),
        measure_cache: Mutex::new(HashMap::new()),
        ui_tasks: Mutex::new(HashMap::new()),
        next_task_id: AtomicU64::new(1),
        callbacks: Mutex::new(HashMap::new()),
        next_callback_id: AtomicU64::new(1),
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
            previous.shared.request_quit();
        }
    }
    support::log_info(&format!(
        "bridge initialized session={session} density={} dark={} content={content_px:?}",
        runtime.density, runtime.theme.dark
    ));
    Ok(session)
}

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

pub(super) fn finish_session(session: u64) {
    if session == 0 {
        return;
    }
    // Keep the session registered while finish_host runs so the UI task
    // trampoline (nativeOnEvent -> active_runtime_for_callback) can still
    // resolve this runtime. Only then remove it.
    let runtime = with_registry(|registry| registry.runtimes.get(&session).cloned());
    if let Some(runtime) = runtime {
        runtime.shared.mark_finished();
        if let Err(err) = runtime.finish_host() {
            support::log_warn(&format!("finishHost during session teardown failed: {err}"));
        }
    }
    remove_session(session);
}

// ---- Java -> Rust callbacks (called on the Java UI thread, non-blocking) ----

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
    dispatch_event(None, &host, handle, code, int_arg, long_arg, double_arg, text);
}

pub(super) fn handle_event_with_env(
    env: &mut JNIEnv,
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
    dispatch_event(Some(env), &host, handle, code, int_arg, long_arg, double_arg, text);
}

fn dispatch_event(
    env: Option<&mut JNIEnv>,
    host: &Arc<HostRuntime>,
    handle: u64,
    code: i32,
    int_arg: i32,
    long_arg: i64,
    double_arg: f64,
    text: Option<String>,
) {
    match code {
        EVENT_UI_TASK => {
            host.run_ui_task_from_event(long_arg as u64, env);
            return;
        }
        EVENT_UI_CALLBACK => {
            host.invoke_ui_callback_from_event(
                handle, int_arg, long_arg, double_arg, text, env,
            );
            return;
        }
        EVENT_KEY => {
            handle_key_event(host, handle, int_arg, long_arg, double_arg as i32, env);
            return;
        }
        EVENT_ACTIVITY_RESULT => {
            handle_activity_result(host, handle as i32, int_arg, text);
            return;
        }
        EVENT_DESTROY => {
            if let Some(env) = env {
                local_frame(env, |env| {
                    host.dismiss_all_dialogs(env);
                    host.ui_state
                        .shortcuts
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .consumed
                        .clear();
                });
            } else if let Ok(mut env) = host.vm.get_env() {
                local_frame(&mut env, |env| {
                    host.dismiss_all_dialogs(env);
                    host.ui_state
                        .shortcuts
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .consumed
                        .clear();
                });
            }
            super::dialogs::handle_destroy(host);
            return;
        }
        EVENT_CLEAR_KEYS => {
            host.ui_state
                .shortcuts
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .consumed
                .clear();
            return;
        }
        EVENT_FOCUS_CHECK => {
            if let Some(env) = env {
                local_frame(env, |env| {
                    apply_pending_focus_for_window(env, host, None);
                    ensure_focused_visible(env, host);
                });
            } else if let Ok(mut env) = host.vm.get_env() {
                local_frame(&mut env, |env| {
                    apply_pending_focus_for_window(env, &host, None);
                    ensure_focused_visible(env, &host);
                });
            }
            return;
        }
        EVENT_ACCESSIBILITY_STATE => {
            let active = int_arg != 0;
            host.accessibility_active.store(active, Ordering::Release);
            host.shared
                .push_event(NativeEvent::AccessibilityStateChanged(active));
            return;
        }
        EVENT_FOCUS_CHANGED => {
            if let Some(env) = env {
                local_frame(env, |env| {
                    handle_focus_changed(env, host, handle, int_arg != 0)
                });
            } else if let Ok(mut env) = host.vm.get_env() {
                local_frame(&mut env, |env| {
                    handle_focus_changed(env, &host, handle, int_arg != 0)
                });
            }
            host.shared
                .push_event(NativeEvent::FocusChanged(handle, int_arg != 0));
            return;
        }
        EVENT_SLIDER_PROGRESS => {
            host.shared
                .push_event(NativeEvent::SliderProgress(handle, int_arg, long_arg != 0));
            return;
        }
        EVENT_TOUCH => {
            let packed = long_arg as u64;
            let x = f32::from_bits((packed >> 32) as u32) as f64;
            let y = f32::from_bits(packed as u32) as f64;
            let time_ms = double_arg as i64;
            host.shared
                .push_event(NativeEvent::Touch(handle, int_arg, x, y, time_ms));
            return;
        }
        EVENT_A11Y_ACTION => {
            host.shared.push_event(NativeEvent::GridAccessibility(
                handle,
                long_arg as i32,
                int_arg,
            ));
            return;
        }
        EVENT_CANVAS_FRAME_REJECTED => {
            host.shared
                .push_event(NativeEvent::CanvasFrameRejected(handle, int_arg != 0));
            return;
        }
        EVENT_CANVAS_FRAME_DRAWN => {
            host.shared.push_event(NativeEvent::CanvasFrameDrawn(handle));
            return;
        }
        EVENT_EDITOR_ACTION => {
            host.shared
                .push_event(NativeEvent::EditorAction(handle, int_arg));
            return;
        }
        EVENT_COMBO_SELECTED => {
            host.shared
                .push_event(NativeEvent::ComboSelected(handle, int_arg.max(0) as usize));
            return;
        }
        EVENT_GRID_SCROLL => {
            let h = text
                .as_deref()
                .and_then(|v| v.parse::<f32>().ok())
                .unwrap_or(0.0);
            host.shared.push_event(NativeEvent::GridScroll(
                handle,
                int_arg,
                long_arg as i32,
                h,
                double_arg as f32,
            ));
            return;
        }
        _ => {}
    }
    if code == EVENT_TEXT_CHANGED
        && host
            .ui_state
            .suppressed_text
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(&handle)
    {
        return;
    }
    if code == EVENT_TEXT_CHANGED {
        if let Some(rich) = host
            .ui_state
            .rich_edits
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_mut(&handle)
        {
            rich.user_edited = true;
            rich.initial_reset_pending = false;
            rich.generation = rich.generation.wrapping_add(1);
        }
    }
    let event = match code {
        EVENT_CLICKED => NativeEvent::Click(handle),
        EVENT_TEXT_CHANGED => NativeEvent::TextChanged(handle, text.unwrap_or_default()),
        EVENT_SELECTION_CHANGED => {
            NativeEvent::SelectionChanged(handle, parse_selection_text(text.as_deref()))
        }
        EVENT_CHECK_TOGGLED => NativeEvent::CheckToggled(handle, int_arg != 0),
        EVENT_VALUE_CHANGED => NativeEvent::ValueChanged(handle, long_arg),
        EVENT_VALUE_CHANGED_FLOAT => NativeEvent::ValueChangedFloat(handle, double_arg),
        EVENT_TAB_CHANGED => NativeEvent::TabChanged(handle, int_arg.max(0) as usize),
        EVENT_ROW_CLICKED => NativeEvent::RowClicked(handle, int_arg.max(0) as usize),
        EVENT_ROW_DOUBLE_CLICKED => {
            NativeEvent::RowDoubleClicked(handle, int_arg.max(0) as usize)
        }
        EVENT_ROW_RIGHT_CLICKED => {
            NativeEvent::RowRightClicked(handle, int_arg.max(0) as usize)
        }
        EVENT_HEADER_CLICKED => NativeEvent::HeaderClicked(handle, int_arg.max(0) as usize),
        EVENT_INPUT_MOUSE_DOWN => NativeEvent::Input(
            handle,
            crate::input::InputEvent::MouseDown {
                x: int_arg,
                y: long_arg as i32,
                button: mouse_button(double_arg.round() as i32),
            },
        ),
        EVENT_INPUT_MOUSE_UP => NativeEvent::Input(
            handle,
            crate::input::InputEvent::MouseUp {
                x: int_arg,
                y: long_arg as i32,
                button: mouse_button(double_arg.round() as i32),
            },
        ),
        EVENT_INPUT_MOUSE_MOVE => NativeEvent::Input(
            handle,
            crate::input::InputEvent::MouseMove {
                x: int_arg,
                y: long_arg as i32,
            },
        ),
        EVENT_INPUT_MOUSE_ENTER => {
            NativeEvent::Input(handle, crate::input::InputEvent::MouseEnter)
        }
        EVENT_INPUT_MOUSE_LEAVE => {
            NativeEvent::Input(handle, crate::input::InputEvent::MouseLeave)
        }
        EVENT_INPUT_WHEEL => NativeEvent::Input(
            handle,
            parse_wheel(text.as_deref(), int_arg, long_arg as i32),
        ),
        EVENT_INPUT_KEY => {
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
        EVENT_INPUT_TEXT => NativeEvent::Input(
            handle,
            crate::input::InputEvent::Text(text.unwrap_or_default()),
        ),
        EVENT_INPUT_PREEDIT => NativeEvent::Input(
            handle,
            crate::input::InputEvent::Preedit {
                text: text.unwrap_or_default(),
                cursor: (int_arg >= 0).then_some(int_arg as usize),
            },
        ),
        EVENT_INPUT_FOCUS => {
            NativeEvent::Input(handle, crate::input::InputEvent::Focus(int_arg != 0))
        }
        EVENT_OPEN_URL => NativeEvent::OpenUrl(text.unwrap_or_default()),
        EVENT_CONTEXT_MENU_REQUEST => {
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
        EVENT_WINDOW_CANCELLED => NativeEvent::WindowCancelled(handle),
        EVENT_WINDOW_RESIZED => NativeEvent::WindowResized(handle, int_arg, long_arg as i32),
        EVENT_SHORTCUT_TRIGGERED => {
            NativeEvent::ShortcutTriggered(handle, int_arg != 0, text.unwrap_or_default())
        }
        other => {
            support::log_warn(&format!("unknown Android widget event code {other}"));
            return;
        }
    };
    host.shared.push_event(event);
}

// ---- Synchronous UI-side callback handlers ---------------------------------

static NEXT_FOCUS_TOKEN: AtomicU64 = AtomicU64::new(1);

fn focus_identity(host: &HostRuntime, id: u64) -> (u64, u64) {
    let target = {
        let targets = host
            .ui_state
            .focus_targets
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        targets
            .get(&id)
            .map(|entry| (entry.owner_handle, entry.window))
    };
    if let Some(identity) = target {
        return identity;
    }
    let window = {
        let views = host.ui_state.views.lock().unwrap_or_else(|e| e.into_inner());
        views.get(&id).map(|entry| entry.window).unwrap_or(0)
    };
    (id, window)
}

fn handle_focus_changed(env: &mut JNIEnv, host: &HostRuntime, handle: u64, has_focus: bool) {
    let (_, window) = focus_identity(host, handle);
    {
        let mut focus = host.ui_state.focus.lock().unwrap_or_else(|e| e.into_inner());
        if has_focus {
            focus.focused_handle = Some(handle);
            if window != 0 {
                focus.last_focused_by_window.insert(window, handle);
            }
        } else if focus.focused_handle == Some(handle) {
            // Keep last_focused_by_window so a closing dialog can restore focus.
            focus.focused_handle = None;
        }
    }
    if has_focus {
        if let Some(rich) = host
            .ui_state
            .rich_edits
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_mut(&handle)
        {
            rich.initial_reset_pending = false;
            rich.generation = rich.generation.wrapping_add(1);
        }
    }
    host.request_focus_check(env);
}

pub(super) fn register_focus_target(host: &HostRuntime, handle: u64, target: GlobalRef) {
    let window = {
        let views = host.ui_state.views.lock().unwrap_or_else(|e| e.into_inner());
        views.get(&handle).map(|entry| entry.window).unwrap_or(0)
    };
    host.ui_state
        .focus_targets
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(
            handle,
            FocusTarget {
                view: target,
                owner_handle: handle,
                window,
            },
        );
}

static NEXT_SYNTHETIC_FOCUS_ID: AtomicU64 = AtomicU64::new(1u64 << 61);

pub(super) fn register_focus_view(
    host: &HostRuntime,
    owner_handle: u64,
    view: GlobalRef,
) -> u64 {
    let window = {
        let views = host.ui_state.views.lock().unwrap_or_else(|e| e.into_inner());
        views
            .get(&owner_handle)
            .map(|entry| entry.window)
            .unwrap_or(0)
    };
    let id = NEXT_SYNTHETIC_FOCUS_ID.fetch_add(1, Ordering::SeqCst);
    host.ui_state
        .focus_targets
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(
            id,
            FocusTarget {
                view,
                owner_handle,
                window,
            },
        );
    id
}

pub(super) fn unregister_focus_target(host: &HostRuntime, id: u64) {
    if id == 0 {
        return;
    }
    host.ui_state
        .focus_targets
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&id);
    let mut focus = host.ui_state.focus.lock().unwrap_or_else(|e| e.into_inner());
    if focus.focused_handle == Some(id) {
        focus.focused_handle = None;
    }
    focus
        .last_focused_by_window
        .retain(|_, target| *target != id);
}

pub(super) fn remove_focus_target(host: &HostRuntime, handle: u64) {
    host.ui_state
        .focus_targets
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&handle);
}

fn focus_target_ref(host: &HostRuntime, handle: u64) -> Option<GlobalRef> {
    if let Some(target) = host
        .ui_state
        .focus_targets
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&handle)
        .map(|entry| entry.view.clone())
    {
        return Some(target);
    }
    host.view_ref(handle)
}

pub(super) fn has_pending_focus(host: &HostRuntime, handle: u64) -> bool {
    let focus = host.ui_state.focus.lock().unwrap_or_else(|e| e.into_inner());
    focus.pending_focus.contains_key(&handle)
}

fn walk_views_contains(views: &HashMap<u64, super::runtime::ViewEntry>, start: u64, ancestor: u64) -> bool {
    let mut current = start;
    for _ in 0..512 {
        if current == ancestor {
            return true;
        }
        let Some(entry) = views.get(&current) else {
            break;
        };
        match entry.parent {
            Some(parent) if parent != 0 => current = parent,
            _ => break,
        }
    }
    false
}

pub(super) fn pending_focus_within(host: &HostRuntime, ancestor: u64) -> bool {
    if ancestor == 0 {
        return false;
    }
    let pending: Vec<u64> = {
        let focus = host.ui_state.focus.lock().unwrap_or_else(|e| e.into_inner());
        focus.pending_focus.keys().copied().collect()
    };
    if pending.is_empty() {
        return false;
    }
    let owners: Vec<u64> = pending
        .into_iter()
        .map(|handle| focus_identity(host, handle).0)
        .collect();
    let views = host.ui_state.views.lock().unwrap_or_else(|e| e.into_inner());
    owners
        .into_iter()
        .any(|owner| walk_views_contains(&views, owner, ancestor))
}

pub(super) fn focused_owner_within(host: &HostRuntime, ancestor: u64) -> Option<u64> {
    if ancestor == 0 {
        return None;
    }
    let focused = {
        let focus = host.ui_state.focus.lock().unwrap_or_else(|e| e.into_inner());
        focus.focused_handle
    }?;
    let owner = focus_identity(host, focused).0;
    if owner == ancestor {
        return Some(owner);
    }
    let views = host.ui_state.views.lock().unwrap_or_else(|e| e.into_inner());
    walk_views_contains(&views, owner, ancestor).then_some(owner)
}

pub(super) fn focus_within(host: &HostRuntime, ancestor: u64) -> bool {
    focused_owner_within(host, ancestor).is_some()
}

fn set_target_focusable(env: &mut JNIEnv, target: &JObject<'_>) {
    let _ = api::call_void(
        env,
        target,
        "android/view/View",
        "setFocusable",
        "(Z)V",
        &[JValue::Bool(1)],
    );
    let _ = api::call_void(
        env,
        target,
        "android/view/View",
        "setFocusableInTouchMode",
        "(Z)V",
        &[JValue::Bool(1)],
    );
}

fn show_keyboard_for_target(env: &mut JNIEnv, host: &HostRuntime, target: &GlobalRef) {
    if class_is(env, target.as_obj(), "android/widget/EditText") {
        let post_target = target.clone();
        let _ = host.post_ui_delayed(0, move |env, host| {
            let attached = api::call_bool(
                env,
                post_target.as_obj(),
                "android/view/View",
                "isAttachedToWindow",
                "()Z",
                &[],
            )
            .unwrap_or(false);
            let focused = api::call_bool(
                env,
                post_target.as_obj(),
                "android/view/View",
                "hasFocus",
                "()Z",
                &[],
            )
            .unwrap_or(false);
            if attached && focused {
                api::show_soft_keyboard(env, host, post_target.as_obj());
            }
            Ok(())
        });
    } else if class_is(env, target.as_obj(), "dev/rsfusion/android/host/NativeCanvasView") {
        let _ = call_method(
            env,
            target.as_obj(),
            "dev/rsfusion/android/host/NativeCanvasView",
            "showSoftKeyboard",
            "()V",
            &[],
        );
    }
}

fn hide_keyboard_for_target(env: &mut JNIEnv, host: &HostRuntime, target: &JObject<'_>) {
    if class_is(env, target, "android/widget/EditText") {
        api::hide_soft_keyboard(env, host, target);
    } else if class_is(env, target, "dev/rsfusion/android/host/NativeCanvasView") {
        let _ = call_method(
            env,
            target,
            "dev/rsfusion/android/host/NativeCanvasView",
            "hideSoftKeyboard",
            "()V",
            &[],
        );
    }
}

fn attempt_pending_focus(
    env: &mut JNIEnv,
    host: &HostRuntime,
    handle: u64,
    token: u64,
    attempt: u32,
) {
    let still_pending = {
        let focus = host.ui_state.focus.lock().unwrap_or_else(|e| e.into_inner());
        focus.pending_focus.get(&handle).copied() == Some(token)
    };
    if !still_pending {
        return;
    }
    let Some(target) = focus_target_ref(host, handle) else {
        let mut focus = host.ui_state.focus.lock().unwrap_or_else(|e| e.into_inner());
        if focus.pending_focus.get(&handle).copied() == Some(token) {
            focus.pending_focus.remove(&handle);
        }
        return;
    };
    let attached = api::call_bool(env, &target, "android/view/View", "isAttachedToWindow", "()Z", &[])
        .unwrap_or(false);
    if !attached {
        // Attachment/layout/dialog-show paths call apply_pending_focus again.
        return;
    }
    set_target_focusable(env, &target);
    let focused = api::call_bool(env, &target, "android/view/View", "requestFocus", "()Z", &[])
        .unwrap_or(false);
    if focused {
        let width = api::call_i32(env, &target, "android/view/View", "getWidth", "()I", &[])
            .unwrap_or(0);
        let height = api::call_i32(env, &target, "android/view/View", "getHeight", "()I", &[])
            .unwrap_or(0);
        let sized = width > 0 && height > 0;
        if sized {
            let mut focus = host.ui_state.focus.lock().unwrap_or_else(|e| e.into_inner());
            if focus.pending_focus.get(&handle).copied() == Some(token) {
                focus.pending_focus.remove(&handle);
            }
            drop(focus);
        }
        show_keyboard_for_target(env, host, &target);
        host.request_focus_check(env);
        if !sized && attempt < 5 {
            let _ = host.post_ui_delayed(16, move |env, host| {
                attempt_pending_focus(env, host, handle, token, attempt + 1);
                Ok(())
            });
        }
        return;
    }
    if attempt < 5 {
        let _ = host.post_ui_delayed(16, move |env, host| {
            attempt_pending_focus(env, host, handle, token, attempt + 1);
            Ok(())
        });
    }
}

pub(super) fn request_widget_focus(host: &Arc<HostRuntime>, handle: u64) {
    let token = NEXT_FOCUS_TOKEN.fetch_add(1, Ordering::SeqCst).max(1);
    {
        let mut focus = host.ui_state.focus.lock().unwrap_or_else(|e| e.into_inner());
        focus.pending_focus.insert(handle, token);
    }
    let _ = host.post_ui(move |env, host| {
        attempt_pending_focus(env, host, handle, token, 0);
        Ok(())
    });
}

pub(super) fn clear_widget_focus(host: &Arc<HostRuntime>, handle: u64) {
    {
        let mut focus = host.ui_state.focus.lock().unwrap_or_else(|e| e.into_inner());
        focus.pending_focus.remove(&handle);
    }
    let _ = host.post_ui(move |env, host| {
        clear_focus_handle_ui(env, host, handle, true);
        Ok(())
    });
}

fn clear_focus_handle_ui(
    env: &mut JNIEnv,
    host: &HostRuntime,
    handle: u64,
    clear_saved: bool,
) {
    {
        let mut focus = host.ui_state.focus.lock().unwrap_or_else(|e| e.into_inner());
        focus.pending_focus.remove(&handle);
        if focus.focused_handle == Some(handle) {
            focus.focused_handle = None;
        }
    }
    if let Some(target) = focus_target_ref(host, handle) {
        if api::call_bool(env, &target, "android/view/View", "hasFocus", "()Z", &[])
            .unwrap_or(false)
        {
            hide_keyboard_for_target(env, host, &target);
            let _ = api::call_void(env, &target, "android/view/View", "clearFocus", "()V", &[]);
        }
        if clear_saved {
            let mut focus = host.ui_state.focus.lock().unwrap_or_else(|e| e.into_inner());
            let mut remove_windows = Vec::new();
            for (&window, &saved) in focus.last_focused_by_window.iter() {
                if saved == handle {
                    remove_windows.push(window);
                    continue;
                }
                if let Some(saved_view) = focus_target_ref(host, saved) {
                    if env.is_same_object(saved_view.as_obj(), target.as_obj()).unwrap_or(false) {
                        remove_windows.push(window);
                    }
                }
            }
            for window in remove_windows {
                focus.last_focused_by_window.remove(&window);
            }
        }
    }
    host.request_focus_check(env);
}

pub(super) fn clear_focus_now(env: &mut JNIEnv, host: &HostRuntime, handle: u64) {
    clear_focus_handle_ui(env, host, handle, true);
}

pub(super) fn apply_pending_focus_for_window(
    env: &mut JNIEnv,
    host: &HostRuntime,
    window: Option<u64>,
) {
    let pending: Vec<(u64, u64)> = {
        let focus = host.ui_state.focus.lock().unwrap_or_else(|e| e.into_inner());
        focus.pending_focus.iter().map(|(&h, &t)| (h, t)).collect()
    };
    if pending.is_empty() {
        return;
    }
    let window_of: HashMap<u64, u64> = {
        let views = host.ui_state.views.lock().unwrap_or_else(|e| e.into_inner());
        views.iter().map(|(&h, e)| (h, e.window)).collect()
    };
    for (handle, token) in pending {
        if let Some(wanted) = window {
            if window_of.get(&handle).copied() != Some(wanted) {
                continue;
            }
        } else if !window_of.contains_key(&handle) {
            continue;
        }
        attempt_pending_focus(env, host, handle, token, 0);
    }
}

pub(super) fn clear_pending_focus_for_window(host: &HostRuntime, window: u64) {
    if window == 0 {
        return;
    }
    let handles: Vec<u64> = {
        let views = host.ui_state.views.lock().unwrap_or_else(|e| e.into_inner());
        views
            .iter()
            .filter(|(_, entry)| entry.window == window)
            .map(|(&handle, _)| handle)
            .collect()
    };
    let mut focus = host.ui_state.focus.lock().unwrap_or_else(|e| e.into_inner());
    for handle in handles {
        focus.pending_focus.remove(&handle);
    }
    focus.last_focused_by_window.remove(&window);
}

fn find_focus_handle_for_view(
    host: &HostRuntime,
    env: &mut JNIEnv,
    view: &JObject,
) -> Option<u64> {
    let targets: Vec<(u64, GlobalRef)> = {
        let map = host
            .ui_state
            .focus_targets
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        map.iter()
            .map(|(&id, entry)| (id, entry.view.clone()))
            .collect()
    };
    for (id, candidate) in targets {
        if env
            .is_same_object(candidate.as_obj(), view)
            .unwrap_or(false)
        {
            return Some(id);
        }
    }
    let views: Vec<(u64, GlobalRef)> = {
        let map = host.ui_state.views.lock().unwrap_or_else(|e| e.into_inner());
        map.iter()
            .map(|(&id, entry)| (id, entry.view.clone()))
            .collect()
    };
    for (id, candidate) in views {
        if env
            .is_same_object(candidate.as_obj(), view)
            .unwrap_or(false)
        {
            return Some(id);
        }
    }
    None
}

fn view_belongs_to_root(env: &mut JNIEnv, view: &JObject, root: &JObject) -> bool {
    let Ok(mut current) = env.new_local_ref(view) else {
        return false;
    };
    for _ in 0..512 {
        if env
            .is_same_object(&current, root)
            .unwrap_or(false)
        {
            return true;
        }
        let Ok(parent) = call_method(
            env,
            &current,
            "android/view/View",
            "getParent",
            "()Landroid/view/ViewParent;",
            &[],
        )
        .and_then(ret_object)
        else {
            return false;
        };
        if parent.is_null() || !class_is(env, &parent, "android/view/View") {
            return false;
        }
        let _ = env.delete_local_ref(current);
        current = parent;
    }
    false
}

fn restore_window_focus(env: &mut JNIEnv, host: &HostRuntime, window: u64) -> bool {
    let Some(handle) = ({
        let focus = host.ui_state.focus.lock().unwrap_or_else(|e| e.into_inner());
        focus.last_focused_by_window.get(&window).copied()
    }) else {
        return false;
    };
    let (owner, target_window) = focus_identity(host, handle);
    let _ = owner;
    if target_window != 0 && target_window != window {
        host.ui_state
            .focus
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .last_focused_by_window
            .remove(&window);
        return false;
    }
    let Some(target) = focus_target_ref(host, handle) else {
        host.ui_state
            .focus
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .last_focused_by_window
            .remove(&window);
        return false;
    };
    let usable = api::call_bool(env, &target, "android/view/View", "isAttachedToWindow", "()Z", &[])
        .unwrap_or(false)
        && api::call_bool(env, &target, "android/view/View", "isShown", "()Z", &[]).unwrap_or(false)
        && api::call_bool(env, &target, "android/view/View", "isEnabled", "()Z", &[]).unwrap_or(false);
    if !usable {
        host.ui_state
            .focus
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .last_focused_by_window
            .remove(&window);
        return false;
    }
    // If a newer real focus already owns the target window (for example a
    // toolbar control or an untracked native edit), keep it and update the
    // saved focus target instead of clobbering it.
    let main = host.main_window_handle.load(Ordering::SeqCst);
    let window_root = if window == main {
        Some(host.root.clone())
    } else {
        let view = {
            let views = host.ui_state.views.lock().unwrap_or_else(|e| e.into_inner());
            views.get(&window).map(|entry| entry.view.clone())
        };
        view
    };
    if let Some(window_root) = window_root {
        let current = api::call_obj(
            env,
            window_root.as_obj(),
            "android/view/View",
            "getRootView",
            "()Landroid/view/View;",
            &[],
        )
        .ok()
        .filter(|root_view| !root_view.is_null())
        .and_then(|root_view| {
            api::call_obj(
                env,
                &root_view,
                "android/view/View",
                "findFocus",
                "()Landroid/view/View;",
                &[],
            )
            .ok()
        })
        .filter(|current| !current.is_null());
        if let Some(current) = current {
            let is_target = env
                .is_same_object(&current, target.as_obj())
                .unwrap_or(false);
            let is_root = env
                .is_same_object(&current, host.root.as_obj())
                .unwrap_or(false);
            let focused_now = api::call_bool(env, &current, "android/view/View", "isFocused", "()Z", &[])
                .unwrap_or(false);
            if !is_target
                && !is_root
                && focused_now
                && view_belongs_to_root(env, &current, window_root.as_obj())
            {
                let new_handle = if let Some(existing) =
                    find_focus_handle_for_view(host, env, &current)
                {
                    Some(existing)
                } else {
                    env.new_global_ref(&current)
                        .ok()
                        .map(|view| register_focus_view(host, window, view))
                };
                if let Some(new_handle) = new_handle {
                    let mut focus =
                        host.ui_state.focus.lock().unwrap_or_else(|e| e.into_inner());
                    focus.focused_handle = Some(new_handle);
                    focus.last_focused_by_window.insert(window, new_handle);
                    drop(focus);
                    host.request_focus_check(env);
                    return true;
                }
            }
        }
    }
    set_target_focusable(env, &target);
    let focused = api::call_bool(env, &target, "android/view/View", "requestFocus", "()Z", &[])
        .unwrap_or(false);
    if focused {
        {
            let mut focus = host.ui_state.focus.lock().unwrap_or_else(|e| e.into_inner());
            focus.focused_handle = Some(handle);
            focus.pending_focus.remove(&handle);
            focus.last_focused_by_window.insert(window, handle);
        }
        host.request_focus_check(env);
        return true;
    }
    false
}

fn clear_focus_to_root(env: &mut JNIEnv, host: &HostRuntime) {
    {
        let mut focus = host.ui_state.focus.lock().unwrap_or_else(|e| e.into_inner());
        focus.focused_handle = None;
        let main = host.main_window_handle.load(Ordering::SeqCst);
        if main != 0 {
            focus.last_focused_by_window.remove(&main);
        }
    }
    let root = host.root.clone();
    let _ = api::call_void(env, root.as_obj(), "android/view/View", "setFocusable", "(Z)V", &[JValue::Bool(1)]);
    let _ = api::call_void(
        env,
        root.as_obj(),
        "android/view/View",
        "setFocusableInTouchMode",
        "(Z)V",
        &[JValue::Bool(1)],
    );
    let _ = api::call_bool(env, root.as_obj(), "android/view/View", "requestFocus", "()Z", &[]);
    host.request_focus_check(env);
}

pub(super) fn focus_after_window_destroyed(
    host: &Arc<HostRuntime>,
    window_handle: u64,
    previous_handle: u64,
    was_main: bool,
) {
    clear_pending_focus_for_window(host, window_handle);
    let _ = host.post_ui(move |env, host| {
        if was_main {
            let mut focus = host.ui_state.focus.lock().unwrap_or_else(|e| e.into_inner());
            focus.focused_handle = None;
            focus.pending_focus.clear();
            host.request_focus_check(env);
            return Ok(());
        }
        if previous_handle != 0 && restore_window_focus(env, host, previous_handle) {
            return Ok(());
        }
        {
            let mut focus = host.ui_state.focus.lock().unwrap_or_else(|e| e.into_inner());
            focus.focused_handle = None;
        }
        let main = host.main_window_handle.load(Ordering::SeqCst);
        if previous_handle == 0 || previous_handle == main {
            clear_focus_to_root(env, host);
        } else {
            host.request_focus_check(env);
        }
        Ok(())
    });
}

pub(super) fn sync_shortcuts_active(host: &HostRuntime) {
    let active = {
        let mut shortcuts = host.ui_state.shortcuts.lock().unwrap_or_else(|e| e.into_inner());
        let active = !shortcuts.window.is_empty()
            || !shortcuts.toolbar.is_empty()
            || !shortcuts.widget.is_empty();
        if !active {
            shortcuts.consumed.clear();
        }
        active
    };
    let result = host.java_call_core(|env, ui| {
        let value = call_method(
            env,
            ui,
            "dev/rsfusion/android/host/AndroidHost",
            "setShortcutsActive",
            "(Z)V",
            &[JValue::Bool(bool_arg(active))],
        )?;
        ret_void(value)
    });
    if let Err(err) = result {
        support::log_warn(&format!("setShortcutsActive failed: {err}"));
    }
}

pub(super) fn ensure_focused_visible(env: &mut JNIEnv, host: &HostRuntime) {
    let focused = {
        let focus = host.ui_state.focus.lock().unwrap_or_else(|e| e.into_inner());
        focus.focused_handle
    };
    let content = &host.content;
    let Some(handle) = focused else {
        let _ = call_method(
            env,
            content,
            "android/view/View",
            "setTranslationY",
            "(F)V",
            &[JValue::Float(0.0)],
        );
        return;
    };
    let Some(view) = focus_target_ref(host, handle) else {
        return;
    };
    if env.is_same_object(&view, content).unwrap_or(false) {
        return;
    }
    let mut left = match call_method(env, &view, "android/view/View", "getLeft", "()I", &[]) {
        Ok(v) => ret_int(v).unwrap_or(0) as f32,
        Err(_) => return,
    };
    let mut top = match call_method(env, &view, "android/view/View", "getTop", "()I", &[]) {
        Ok(v) => ret_int(v).unwrap_or(0) as f32,
        Err(_) => return,
    };
    let translation_x = ret_float(
        call_method(
            env,
            &view,
            "android/view/View",
            "getTranslationX",
            "()F",
            &[],
        )
        .unwrap_or(JValueOwned::Float(0.0)),
    )
    .unwrap_or(0.0);
    let translation_y = ret_float(
        call_method(
            env,
            &view,
            "android/view/View",
            "getTranslationY",
            "()F",
            &[],
        )
        .unwrap_or(JValueOwned::Float(0.0)),
    )
    .unwrap_or(0.0);
    let width = ret_int(
        call_method(env, &view, "android/view/View", "getWidth", "()I", &[])
            .unwrap_or(JValueOwned::Int(0)),
    )
    .unwrap_or(0) as f32;
    let height = ret_int(
        call_method(env, &view, "android/view/View", "getHeight", "()I", &[])
            .unwrap_or(JValueOwned::Int(0)),
    )
    .unwrap_or(0) as f32;
    left += translation_x;
    top += translation_y;
    let right = left + width;
    let mut bottom = top + height;
    let mut parent = match call_method(env, &view, "android/view/View", "getParent", "()Landroid/view/ViewParent;", &[]) {
        Ok(v) => ret_object(v).ok(),
        Err(_) => None,
    };
    let mut depth = 0;
    while let Some(parent_obj) = parent {
        if parent_obj.is_null() {
            return;
        }
        if env.is_same_object(&parent_obj, content).unwrap_or(false) {
            break;
        }
        if !class_is(env, &parent_obj, "android/view/View") {
            return;
        }
        let p_top = ret_int(
            call_method(env, &parent_obj, "android/view/View", "getTop", "()I", &[])
                .unwrap_or(JValueOwned::Int(0)),
        )
        .unwrap_or(0) as f32;
        let p_ty = ret_float(
            call_method(
                env,
                &parent_obj,
                "android/view/View",
                "getTranslationY",
                "()F",
                &[],
            )
            .unwrap_or(JValueOwned::Float(0.0)),
        )
        .unwrap_or(0.0);
        let p_sy = ret_int(
            call_method(env, &parent_obj, "android/view/View", "getScrollY", "()I", &[])
                .unwrap_or(JValueOwned::Int(0)),
        )
        .unwrap_or(0) as f32;
        let dy = p_top + p_ty - p_sy;
        top += dy;
        bottom += dy;
        parent = match call_method(
            env,
            &parent_obj,
            "android/view/View",
            "getParent",
            "()Landroid/view/ViewParent;",
            &[],
        ) {
            Ok(v) => ret_object(v).ok(),
            Err(_) => None,
        };
        depth += 1;
        if depth > 512 {
            return;
        }
    }
    let _ = (left, right);
    let content_height = ret_int(
        call_method(env, content, "android/view/View", "getHeight", "()I", &[])
            .unwrap_or(JValueOwned::Int(0)),
    )
    .unwrap_or(0) as f32;
    let content_top = ret_int(
        call_method(env, content, "android/view/View", "getTop", "()I", &[])
            .unwrap_or(JValueOwned::Int(0)),
    )
    .unwrap_or(0) as f32;
    let overflow = bottom - content_height;
    let mut shift = 0.0f32;
    if overflow > 0.0 {
        let max_shift = (content_top + top).max(0.0);
        shift = overflow.min(max_shift);
    }
    let _ = call_method(
        env,
        content,
        "android/view/View",
        "setTranslationY",
        "(F)V",
        &[JValue::Float(-shift)],
    );
}

// ---- Key shortcuts matching on the Java UI thread ---------------------------

fn handle_activity_result(
    host: &Arc<HostRuntime>,
    _request_code: i32,
    _result_code: i32,
    _uri: Option<String>,
) {
    super::dialogs::handle_activity_result(host, _request_code, _result_code, _uri);
}

fn key_event_meta_masks(env: &mut JNIEnv) -> (i32, i32, i32, i32) {
    static MASKS: OnceLock<(i32, i32, i32, i32)> = OnceLock::new();
    *MASKS.get_or_init(|| {
        let get = |env: &mut JNIEnv, name: &'static str| -> i32 {
            get_static_field(env, "android/view/KeyEvent", name, "I")
                .and_then(ret_int)
                .unwrap_or(0)
        };
        (
            get(env, "META_CTRL_MASK"),
            get(env, "META_SHIFT_MASK"),
            get(env, "META_ALT_MASK"),
            get(env, "META_META_MASK"),
        )
    })
}

pub(super) fn key_token_for_test(key_code: i32, unicode: i32) -> Option<String> {
    crate::ports::android_keys::key_token(key_code, unicode)
}

fn keys_equal(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let ach = a.chars().collect::<Vec<_>>();
    let bch = b.chars().collect::<Vec<_>>();
    if ach.len() == 1 && bch.len() == 1 {
        let x = ach[0] as u32;
        let y = bch[0] as u32;
        if x < 128 && y < 128 {
            return (x as u8).to_ascii_lowercase() == (y as u8).to_ascii_lowercase();
        }
    }
    false
}

fn find_binding(
    bindings: Option<&Vec<ShortcutBinding>>,
    key: &str,
    mods: i32,
) -> Option<ShortcutBinding> {
    let list = bindings?;
    for binding in list {
        if binding.mods == mods && keys_equal(&binding.key, key) {
            return Some(binding.clone());
        }
    }
    None
}

fn is_composing_in_hierarchy(env: &mut JNIEnv, view: &JObject) -> bool {
    let Ok(mut current) = env.new_local_ref(view) else {
        return false;
    };
    for _ in 0..64 {
        if class_is(env, &current, "dev/rsfusion/android/host/NativeCanvasView") {
            if let Ok(value) = call_method(
                env,
                &current,
                "dev/rsfusion/android/host/NativeCanvasView",
                "isComposing",
                "()Z",
                &[],
            ) {
                if ret_bool(value).unwrap_or(false) {
                    return true;
                }
            }
        }
        if class_is(env, &current, "android/widget/TextView") {
            if let Ok(editable) = call_method(
                env,
                &current,
                "android/widget/TextView",
                "getEditableText",
                "()Landroid/text/Editable;",
                &[],
            ) {
                if let Ok(editable) = ret_object(editable) {
                    if !editable.is_null() {
                        let start = call_static_method(
                            env,
                            "android/view/inputmethod/BaseInputConnection",
                            "getComposingSpanStart",
                            "(Landroid/text/Spannable;)I",
                            &[JValue::Object(&editable)],
                        )
                        .and_then(ret_int)
                        .unwrap_or(-1);
                        let end = call_static_method(
                            env,
                            "android/view/inputmethod/BaseInputConnection",
                            "getComposingSpanEnd",
                            "(Landroid/text/Spannable;)I",
                            &[JValue::Object(&editable)],
                        )
                        .and_then(ret_int)
                        .unwrap_or(-1);
                        if start >= 0 && end >= 0 {
                            return true;
                        }
                    }
                }
            }
        }
        if class_is(env, &current, "android/view/ViewGroup") {
            match call_method(
                env,
                &current,
                "android/view/ViewGroup",
                "findFocus",
                "()Landroid/view/View;",
                &[],
            ) {
                Ok(value) => match ret_object(value) {
                    Ok(child)
                        if !child.is_null()
                            && !env
                                .is_same_object(&child, &current)
                                .unwrap_or(false) =>
                    {
                        let _ = env.delete_local_ref(current);
                        current = child;
                        continue;
                    }
                    _ => return false,
                },
                Err(_) => return false,
            }
        }
        return false;
    }
    false
}

fn with_jni_env<R>(
    host: &HostRuntime,
    env: Option<&mut JNIEnv>,
    f: impl FnOnce(&mut JNIEnv) -> R,
) -> Option<R> {
    if let Some(env) = env {
        return Some(f(env));
    }
    host.vm.get_env().ok().map(|mut env| f(&mut env))
}

fn find_shortcut_candidate(
    host: &HostRuntime,
    window_handle: u64,
    key: &str,
    mods: i32,
) -> Option<ShortcutBinding> {
    let shortcuts = host
        .ui_state
        .shortcuts
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if shortcuts.window.is_empty() && shortcuts.toolbar.is_empty() && shortcuts.widget.is_empty() {
        return None;
    }
    let focused_handle = {
        let focus = host.ui_state.focus.lock().unwrap_or_else(|e| e.into_inner());
        focus.focused_handle
    };
    if let Some(focused) = focused_handle {
        let (owner_handle, focused_window) = focus_identity(host, focused);
        if focused_window == window_handle {
            let mut target = owner_handle;
            for _ in 0..512 {
                if let Some(binding) = find_binding(shortcuts.widget.get(&target), key, mods) {
                    return Some(binding);
                }
                let parent = {
                    let views = host.ui_state.views.lock().unwrap_or_else(|e| e.into_inner());
                    views.get(&target).and_then(|entry| entry.parent)
                };
                match parent {
                    Some(parent) if parent != 0 => target = parent,
                    _ => break,
                }
            }
        }
    }
    if let Some(binding) = find_binding(shortcuts.toolbar.get(&window_handle), key, mods) {
        return Some(binding);
    }
    find_binding(shortcuts.window.get(&window_handle), key, mods)
}

fn handle_key_event(
    host: &HostRuntime,
    window_handle: u64,
    key_code: i32,
    packed: i64,
    unicode: i32,
    mut env_opt: Option<&mut JNIEnv>,
) {
    let window_handle = if window_handle == 0 {
        host.main_window_handle.load(Ordering::SeqCst)
    } else {
        window_handle
    };
    if window_handle == 0 {
        return;
    }
    let action = (packed & 0xff) as i32;
    let repeat = ((packed >> 8) & 0xff) as i32;
    let meta = (packed >> 16) as i32;
    let mut handled = false;
    let mut set_key_handled = false;
    if action == 1 {
        let mut shortcuts = host
            .ui_state
            .shortcuts
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        handled = shortcuts.consumed.remove(&key_code);
        set_key_handled = handled;
    } else if action == 0 {
        if repeat > 0 {
            let shortcuts = host
                .ui_state
                .shortcuts
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            handled = shortcuts.consumed.contains(&key_code);
            set_key_handled = handled;
        } else {
            {
                let mut shortcuts = host
                    .ui_state
                    .shortcuts
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                shortcuts.consumed.remove(&key_code);
                if shortcuts.window.is_empty()
                    && shortcuts.toolbar.is_empty()
                    && shortcuts.widget.is_empty()
                {
                    return;
                }
            }
            let Some(key) = key_token_for_test(key_code, unicode) else {
                return;
            };
            let result = with_jni_env(host, env_opt.as_deref_mut(), |env| -> bool {
                let masks = key_event_meta_masks(env);
                let (ctrl_mask, shift_mask, alt_mask, meta_mask) = masks;
                if (meta & meta_mask) != 0 {
                    return false;
                }
                let mods = (if (meta & ctrl_mask) != 0 { 1 } else { 0 })
                    | (if (meta & shift_mask) != 0 { 2 } else { 0 })
                    | (if (meta & alt_mask) != 0 { 4 } else { 0 });
                let Some(binding) = find_shortcut_candidate(host, window_handle, &key, mods) else {
                    return false;
                };
                let focused_handle = {
                    let focus = host.ui_state.focus.lock().unwrap_or_else(|e| e.into_inner());
                    focus.focused_handle
                };
                if let Some(focused) = focused_handle {
                    if let Some(target) = focus_target_ref(host, focused) {
                        if is_composing_in_hierarchy(env, target.as_obj()) {
                            return false;
                        }
                    }
                }
                {
                    let mut shortcuts = host
                        .ui_state
                        .shortcuts
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    shortcuts.consumed.insert(key_code);
                }
                host.shared.push_event(NativeEvent::ShortcutTriggered(
                    binding.target,
                    binding.menu_action,
                    binding.action,
                ));
                true
            });
            handled = result.unwrap_or(false);
            set_key_handled = handled;
        }
    }
    if set_key_handled && handled {
        let _ = with_jni_env(host, env_opt.as_deref_mut(), |env| {
            let _ = call_method(
                env,
                host.ui.as_obj(),
                "dev/rsfusion/android/host/AndroidHost",
                "setKeyHandled",
                "(Z)V",
                &[JValue::Bool(1)],
            );
        });
    }
}
