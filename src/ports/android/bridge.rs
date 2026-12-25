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

use jni::objects::{GlobalRef, JObject, JValue};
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
use super::support::{self, guard_if, guard_ok, guard_ok_ret, guard_some, guard_some_ret, if_err, if_ok, if_some, when};

macro_rules! event_codes {
    ($($name:ident = $value:expr),* $(,)?) => {
        $(pub(super) const $name: i32 = $value;)*
    };
}
event_codes! {
    EVENT_UI_TASK = 100, EVENT_UI_CALLBACK = 101, EVENT_KEY = 102, EVENT_ACTIVITY_RESULT = 103,
    EVENT_DESTROY = 104, EVENT_CLEAR_KEYS = 105, EVENT_FOCUS_CHECK = 106, EVENT_ACCESSIBILITY_STATE = 107,
    EVENT_CLICKED = 1, EVENT_TEXT_CHANGED = 2, EVENT_SELECTION_CHANGED = 3, EVENT_CHECK_TOGGLED = 4,
    EVENT_VALUE_CHANGED = 5, EVENT_VALUE_CHANGED_FLOAT = 6, EVENT_TAB_CHANGED = 7, EVENT_ROW_CLICKED = 8,
    EVENT_ROW_DOUBLE_CLICKED = 9, EVENT_ROW_RIGHT_CLICKED = 10, EVENT_HEADER_CLICKED = 11,
    EVENT_INPUT_MOUSE_DOWN = 12, EVENT_INPUT_MOUSE_UP = 13, EVENT_INPUT_MOUSE_MOVE = 14,
    EVENT_INPUT_MOUSE_ENTER = 15, EVENT_INPUT_MOUSE_LEAVE = 16, EVENT_INPUT_WHEEL = 17, EVENT_INPUT_KEY = 18,
    EVENT_INPUT_TEXT = 19, EVENT_INPUT_PREEDIT = 20, EVENT_INPUT_FOCUS = 21, EVENT_OPEN_URL = 22,
    EVENT_CONTEXT_MENU_REQUEST = 23, EVENT_WINDOW_CANCELLED = 24, EVENT_WINDOW_RESIZED = 25,
    EVENT_SHORTCUT_TRIGGERED = 26, EVENT_FOCUS_CHANGED = 27, EVENT_SLIDER_PROGRESS = 28, EVENT_TOUCH = 29,
    EVENT_EDITOR_ACTION = 30, EVENT_COMBO_SELECTED = 31, EVENT_GRID_SCROLL = 32, EVENT_A11Y_ACTION = 33,
    EVENT_CANVAS_FRAME_REJECTED = 34, EVENT_CANVAS_FRAME_DRAWN = 35,
}

/// Events posted from the Java UI thread into the Rust core thread.
#[derive(Debug)]
pub(super) enum NativeEvent {
    Click(u64), TextChanged(u64, String), SelectionChanged(u64, Vec<usize>), CheckToggled(u64, bool),
    ValueChanged(u64, i64), ValueChangedFloat(u64, f64), SliderProgress(u64, i32, bool), ComboSelected(u64, usize),
    SpinNudge(u64, i32), FocusChanged(u64, bool), TabChanged(u64, usize), GridScroll(u64, i32, i32, f32, f32),
    RowClicked(u64, usize), RowDoubleClicked(u64, usize), RowRightClicked(u64, usize), HeaderClicked(u64, usize),
    ContextMenuRequest(u64, Option<usize>, Option<i32>, Option<i32>), WindowCancelled(u64),
    WindowResized(u64, i32, i32), ShortcutTriggered(u64, bool, String), Input(u64, crate::input::InputEvent),
    Touch(u64, i32, f64, f64, i64), GridAccessibility(u64, i32, i32), CanvasFrameRejected(u64, bool),
    CanvasFrameDrawn(u64), GridRetry(u64), EditorAction(u64, i32), OpenUrl(String), Resize,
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
    events: VecDeque<NativeEvent>, tick_pending: bool, quit_requested: bool, finished: bool,
    content_px: Option<(i32, i32)>, active_dialog_requests: HashSet<u64>,
    dialog_responses: HashMap<u64, DialogResponse>, active_progress: HashSet<u64>, progress_cancelled: HashSet<u64>,
}

/// Cross-thread control/event queue shared by the Rust backend, its waker
/// handles and the Java callbacks.
pub(super) struct SharedState { inner: Mutex<QueueInner>, wake: Condvar, }

impl Default for SharedState {
    fn default() -> Self { Self::new(None) }
}

impl SharedState {
    pub(super) fn new(content_px: Option<(i32, i32)>) -> Self {
        Self {
            inner: Mutex::new(QueueInner {
                events: VecDeque::new(), tick_pending: false, quit_requested: false, finished: false, content_px,
                active_dialog_requests: HashSet::new(), dialog_responses: HashMap::new(),
                active_progress: HashSet::new(), progress_cancelled: HashSet::new(),
            }), wake: Condvar::new(),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, QueueInner> { support::lock_or_recover!(self.inner) }

    pub(super) fn content_px(&self) -> Option<(i32, i32)> { self.lock().content_px }

    pub(super) fn is_quit_requested(&self) -> bool { self.lock().quit_requested }

    pub(super) fn is_finished(&self) -> bool { self.lock().finished }

    pub(super) fn push_event(&self, event: NativeEvent) {
        let mut inner = self.lock();
        guard_if!(inner.quit_requested || inner.finished);
        inner.events.push_back(event);
        self.wake.notify_all();
    }

    pub(super) fn push_resize(&self, width: i32, height: i32) {
        guard_if!(width <= 0 || height <= 0);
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
        guard_if!(inner.quit_requested || inner.finished);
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
        guard_if!(progress_id == 0 || inner.quit_requested || inner.finished, false);
        inner.active_progress.insert(progress_id);
        true
    }

    pub(super) fn mark_progress_cancelled(&self, progress_id: u64) -> bool {
        let mut inner = self.lock();
        if progress_id == 0 || inner.quit_requested || inner.finished || !inner.active_progress.contains(&progress_id)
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
        guard_if!(inner.quit_requested || inner.finished, false);
        inner.active_dialog_requests.insert(request_id);
        true
    }

    pub(super) fn complete_dialog_request(&self, request_id: u64, response: DialogResponse) -> bool {
        let mut inner = self.lock();
        if inner.quit_requested || inner.finished || !inner.active_dialog_requests.contains(&request_id)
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
                    quit: true, tick: false, events: Vec::new(),
                };
            }
            if inner.tick_pending || !inner.events.is_empty() {
                let tick = std::mem::replace(&mut inner.tick_pending, false);
                let events: Vec<NativeEvent> = inner.events.drain(..).collect();
                return EventBatch {
                    quit: false, tick, events,
                };
            }
            inner = self.wake.wait(inner).unwrap_or_else(|e| e.into_inner());
        }
    }
}

type UiTask = Box<dyn FnOnce(&mut JNIEnv, &HostRuntime) + Send + 'static>;
type UiCallback = Arc<dyn Fn(&mut JNIEnv, &HostRuntime, i32, i64, f64, Option<String>) + Send + Sync + 'static>;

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
    pub(super) accessibility_active: AtomicBool, measure_cache: Mutex<HashMap<u64, (i32, i32)>>,
    ui_tasks: Mutex<HashMap<u64, UiTask>>, next_task_id: AtomicU64, callbacks: Mutex<HashMap<u64, UiCallback>>,
    next_callback_id: AtomicU64,
}

impl HostRuntime {
    pub(super) fn invalidate_measure(&self, handle: u64) {
        if_ok!(mut cache = self.measure_cache.lock(), cache.remove(&handle););
    }

    fn java_call_core<F, R>(&self, f: F) -> Result<R, String>
    where
        F: FnOnce(&mut JNIEnv, &JObject) -> Result<R, String>, {
        let mut env = match self.vm.get_env() {
            Ok(env) => env,
            Err(_) => self.vm.attach_current_thread_permanently().map_err(|e| format!("JNI attach failed: {e}"))?,
        };
        let ui_obj = self.ui.as_obj();
        f(&mut env, ui_obj)
    }

    pub(super) fn run_ui_task_inline(&self, env: &mut JNIEnv, task_id: u64) {
        let task = {
            let mut tasks = support::lock_or_recover!(self.ui_tasks);
            tasks.remove(&task_id)
        };
        if let Some(task) = task {
            local_frame(env, |env| task(env, self));
        } else {
            support::log_warn(&format!("Android UI task {task_id} missing or already executed"));
        }
    }

    pub(super) fn run_ui_task_from_event(&self, task_id: u64, env: Option<&mut JNIEnv>) {
        if let Some(env) = env {
            self.run_ui_task_inline(env, task_id);
            return;
        }
        match self.vm.get_env() {
            Ok(mut env) => self.run_ui_task_inline(&mut env, task_id),
            Err(err) => support::log_error(&format!("get_env for UI task {task_id} failed: {err}")),
        }
    }

    pub(super) fn invoke_ui_callback_from_event(&self, callback_id: u64, int_arg: i32, long_arg: i64, double_arg: f64,
        text: Option<String>, env: Option<&mut JNIEnv>) {
        let callback = {
            let callbacks = support::lock_or_recover!(self.callbacks);
            callbacks.get(&callback_id).cloned()
        };
        let Some(callback) = callback else {
            support::log_warn(&format!("Android UI callback {callback_id} is missing"));
            return;
        };
        if let Some(env) = env {
            local_frame(env, |env| callback(env, self, int_arg, long_arg, double_arg, text));
            return;
        }
        match self.vm.get_env() {
            Ok(mut env) => {
                local_frame(&mut env, |env| callback(env, self, int_arg, long_arg, double_arg, text));
            }
            Err(err) => support::log_error(&format!("get_env for UI callback {callback_id} failed: {err}")),
        }
    }

    /// Execute a Rust closure synchronously on the Java UI thread, returning
    /// its result. The core thread blocks while the UI thread runs the closure.
    pub(super) fn call_ui<R, F>(&self, f: F) -> Result<R, String>
    where
        R: Send + 'static, F: FnOnce(&mut JNIEnv, &HostRuntime) -> Result<R, String> + Send + 'static, {
        let slot = Arc::new(Mutex::new(None::<Result<R, String>>));
        let task_slot = Arc::clone(&slot);
        let task_id = self.next_task_id.fetch_add(1, Ordering::SeqCst).max(1);
        let task: UiTask = Box::new(move |env, host| {
            let result = catch_unwind(AssertUnwindSafe(|| f(env, host)))
                .unwrap_or_else(|_| Err("Android UI task panicked".to_string()));
            *task_slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(result);
        });
        {
            let mut tasks = support::lock_or_recover!(self.ui_tasks);
            tasks.insert(task_id, task);
        }
        let call_result = self.java_call_core(|env, ui| {
            let result = jcall!(env, ui, "dev/rsfusion/android/host/AndroidHost",
                "runTask", "(J)V", &[JValue::Long(task_id as jlong)])?;
            ret_void(result)
        });
        if let Err(err) = &call_result {
            let mut tasks = support::lock_or_recover!(self.ui_tasks);
            tasks.remove(&task_id);
            return Err(err.clone());
        }
        let result = slot.lock().unwrap_or_else(|e| e.into_inner()).take();
        match result { Some(result) => result, None => Err(format!("Android UI task {task_id} did not execute")), }
    }

    /// Queue a Rust closure on the Java UI thread without waiting.
    pub(super) fn post_ui<F>(&self, f: F) -> Result<(), String>
    where
        F: FnOnce(&mut JNIEnv, &HostRuntime) -> Result<(), String> + Send + 'static, {
        let task_id = self.next_task_id.fetch_add(1, Ordering::SeqCst).max(1);
        let task: UiTask = Box::new(move |env, host| {
            let result = catch_unwind(AssertUnwindSafe(|| f(env, host)))
                .unwrap_or_else(|_| Err("Android UI task panicked".to_string()));
            if_err!(err = result, support::log_error(&format!("Android UI task {task_id} failed: {err}")););
        });
        {
            let mut tasks = support::lock_or_recover!(self.ui_tasks);
            tasks.insert(task_id, task);
        }
        let call_result = self.java_call_core(|env, ui| {
            let result = jcall!(env, ui, "dev/rsfusion/android/host/AndroidHost",
                "postTask", "(J)V", &[JValue::Long(task_id as jlong)])?;
            ret_void(result)
        });
        if let Err(err) = call_result {
            let mut tasks = support::lock_or_recover!(self.ui_tasks);
            tasks.remove(&task_id);
            return Err(err);
        }
        Ok(())
    }

    pub(super) fn post_ui_delayed<F>(&self, delay_ms: i64, f: F) -> Result<(), String>
    where
        F: FnOnce(&mut JNIEnv, &HostRuntime) -> Result<(), String> + Send + 'static, {
        let task_id = self.next_task_id.fetch_add(1, Ordering::SeqCst).max(1);
        let task: UiTask = Box::new(move |env, host| {
            let result = catch_unwind(AssertUnwindSafe(|| f(env, host)))
                .unwrap_or_else(|_| Err("Android UI task panicked".to_string()));
            if_err!(err = result, support::log_error(&format!("Android UI delayed task {task_id} failed: {err}")););
        });
        {
            let mut tasks = support::lock_or_recover!(self.ui_tasks);
            tasks.insert(task_id, task);
        }
        let call_result = self.java_call_core(|env, ui| {
            let posted = jcall!(env, ui, "dev/rsfusion/android/host/AndroidHost",
                "postDelayedTask", "(JJ)Z", &[JValue::Long(task_id as jlong), JValue::Long(delay_ms as jlong)])
            .and_then(ret_bool)?;
            if posted { Ok(()) } else { Err("Java Looper rejected delayed UI task".to_string()) }
        });
        if let Err(err) = call_result {
            let mut tasks = support::lock_or_recover!(self.ui_tasks);
            tasks.remove(&task_id);
            return Err(err);
        }
        Ok(())
    }

    pub(super) fn register_callback<F>(&self, f: F) -> u64
    where
        F: Fn(&mut JNIEnv, &HostRuntime, i32, i64, f64, Option<String>) + Send + Sync + 'static, {
        let id = self.next_callback_id.fetch_add(1, Ordering::SeqCst).max(1);
        let mut callbacks = support::lock_or_recover!(self.callbacks);
        callbacks.insert(id, Arc::new(f));
        id
    }

    pub(super) fn unregister_callback(&self, id: u64) {
        let mut callbacks = support::lock_or_recover!(self.callbacks);
        callbacks.remove(&id);
    }

    pub(super) fn view_ref(&self, handle: u64) -> Option<GlobalRef> {
        let views = support::lock_or_recover!(self.ui_state.views);
        views.get(&handle).map(|entry| entry.view.clone())
    }

    pub(super) fn post_view<F>(&self, handle: u64, f: F)
    where
        F: FnOnce(&mut JNIEnv, &HostRuntime, &GlobalRef) -> Result<(), String> + Send + 'static, {
        let _ = self.post_ui(move |env, host| {
            if_some!(view = host.view_ref(handle), f(env, host, &view)?;);
            Ok(())
        });
    }

    pub(super) fn post_target<F>(&self, target: Option<GlobalRef>, f: F)
    where
        F: FnOnce(&mut JNIEnv, &HostRuntime, &GlobalRef) -> Result<(), String> + Send + 'static, {
        guard_some!(target = target);
        let _ = self.post_ui(move |env, host| f(env, host, &target));
    }

    pub(super) fn request_focus_check(&self, env: &mut JNIEnv) {
        if let Err(err) = jcall!(env, self.ui.as_obj(), "dev/rsfusion/android/host/AndroidHost",
            "requestEnsureFocusedVisible", "()V", &[]) {
            support::log_warn(&format!("requestEnsureFocusedVisible failed: {err}"));
        }
    }

    pub(super) fn notify_ready(&self) -> Result<(), String> {
        self.java_call_core(|env, ui| {
            let result = jcall!(env, ui, "dev/rsfusion/android/host/AndroidHost", "notifyReady", "()V", &[])?;
            ret_void(result)
        })
    }

    pub(super) fn finish_host(&self) -> Result<(), String> {
        // If teardown runs on the Java UI thread itself (for example
        // nativeStart's core-thread spawn failure path), posting a UI task and
        // waiting would deadlock the Looper. Run teardown directly on that
        // thread instead.
        let on_ui_thread = self.java_call_core(|env, _ui| {
                jcall_static!(env, "dev/rsfusion/android/host/AndroidHost", "isUiThread", "()Z", &[]).and_then(ret_bool)
            }).unwrap_or(false);
        if on_ui_thread {
            return self.java_call_core(|env, ui| {
                self.dismiss_all_dialogs(env);
                let result = jcall!(env, ui, "dev/rsfusion/android/host/AndroidHost", "finishHost", "()V", &[])?;
                ret_void(result)
            });
        }
        let ui_result = self.call_ui(|env, host| {
            host.dismiss_all_dialogs(env);
            // Let Java finish the Activity and clear the content hierarchy.
            let result = jcall!(env, host.ui.as_obj(), "dev/rsfusion/android/host/AndroidHost",
                "finishHost", "()V", &[])?;
            ret_void(result)?;
            Ok(())
        });
        guard_if!(ui_result.is_ok(), ui_result);
        // The task trampoline may already be unavailable during early
        // teardown. AndroidHost.finishHost is idempotent and posts itself to
        // the UI thread when called off-thread, so invoke it directly.
        let fallback = self.java_call_core(|env, ui| {
            let result = jcall!(env, ui, "dev/rsfusion/android/host/AndroidHost", "finishHost", "()V", &[])?;
            ret_void(result)
        });
        match (ui_result, fallback) {
            (Err(err), Ok(())) => {
                support::log_warn(&format!("finishHost UI task failed ({err}); direct finishHost succeeded"));
                Ok(())
            }
            (_, Err(fallback_err)) => Err(fallback_err), (Ok(()), _) => Ok(()),
        }
    }

    pub(super) fn dismiss_all_dialogs(&self, env: &mut JNIEnv) {
        super::widgets::toolbar::teardown(env, self);
        let dialogs: Vec<GlobalRef> = {
            let mut active = support::lock_or_recover!(self.ui_state.active_dialogs);
            active.drain().map(|(_, dialog)| dialog).collect()
        };
        for dialog in dialogs {
            let _ = jcall!(env, &dialog, "android/app/Dialog", "dismiss", "()V", &[]);
        }
        let custom: Vec<DialogUiState> = {
            let mut windows = support::lock_or_recover!(self.ui_state.dialog_windows);
            windows.drain().map(|(_, state)| state).collect()
        };
        for state in custom {
            let _ = jcall!(env, &state.dialog, "android/app/Dialog", "dismiss", "()V", &[]);
            when!(state.layout_callback_id != 0, self.unregister_callback(state.layout_callback_id););
            when!(state.cancel_callback_id != 0, self.unregister_callback(state.cancel_callback_id););
            when!(state.insets_callback_id != 0, self.unregister_callback(state.insets_callback_id););
        }
        support::lock_or_recover!(self.ui_state.shortcuts).consumed.clear();
    }

    pub(super) fn set_dialog_requested_size(&self, handle: u64, width_px: i32, height_px: i32,
    ) -> Result<(i32, i32), String> {
        super::widgets::window::set_dialog_requested_size(self, handle, width_px, height_px)
    }

    pub(super) fn show_dialog(&self, handle: u64) -> Result<(i32, i32), String> {
        super::widgets::window::show_dialog(self, handle)
    }

    pub(super) fn dismiss_dialog(&self, handle: u64) -> Result<(), String> {
        super::widgets::window::dismiss_dialog(self, handle)
    }

    pub(super) fn set_geometry_px(&self, handle: u64, x: i32, y: i32, width: i32, height: i32) -> Result<(), String> {
        self.post_ui(move |env, host| {
            if let Some(view) = host.view_ref(handle) {
                super::android_api::set_geometry_in_parent(env, &view, x, y, width.max(0), height.max(0))?;
                if focus_within(host, handle) || has_pending_focus(host, handle) || pending_focus_within(host, handle)
                {
                    host.request_focus_check(env);
                }
            }
            Ok(())
        })
    }

    pub(super) fn set_canvas(&self, handle: u64, width: i32, height: i32, data: Vec<u8>) -> Result<(), String> {
        self.set_canvas_method(handle, width, height, data, "setCanvas")
    }

    pub(super) fn set_canvas_px(&self, handle: u64, width: i32, height: i32, data: Vec<u8>) -> Result<(), String> {
        guard_some_ret!(view = self.view_ref(handle), Err(format!("canvas view {handle} missing")));
        self.java_call_core(|env, ui| {
            let posted = local_frame(env, |env| -> Result<bool, String> {
                let array = byte_array(env, &data)?;
                ret_bool(jcall!(env, ui, "dev/rsfusion/android/host/AndroidHost",
                    "postCanvasFrame", "(Ldev/rsfusion/android/host/NativeCanvasView;II[B)Z", &[JValue::Object(view.as_obj()), JValue::Int(width), JValue::Int(height), JValue::Object(&array), ])?)
            })?;
            if posted { Ok(()) } else { Err("AndroidHost rejected canvas frame post".to_string()) }
        })
    }

    fn set_canvas_method(&self, handle: u64, width: i32, height: i32, data: Vec<u8>, method: &'static str,
    ) -> Result<(), String> {
        self.post_ui(move |env, host| {
            if let Some(view) = host.view_ref(handle) {
                let array = byte_array(env, &data)?;
                let result = jcall!(env, &view, "dev/rsfusion/android/host/NativeCanvasView",
                    method, "(II[B)V", &[JValue::Int(width), JValue::Int(height), JValue::Object(&array), ])?;
                ret_void(result)?;
            }
            Ok(())
        })
    }

    pub(super) fn destroy_views(&self, handles: &[u64]) -> Result<(), String> {
        guard_if!(handles.is_empty(), Ok(()));
        let handles: Vec<u64> = handles.to_vec();
        self.call_ui(move |env, host| {
            let removed_set: HashSet<u64> = handles.iter().copied().collect();
            let focused = {
                let focus = support::lock_or_recover!(host.ui_state.focus);
                focus.focused_handle
            };
            let target_snapshot: HashMap<u64, (u64, u64)> = {
                let targets = support::lock_or_recover!(host.ui_state.focus_targets);
                targets.iter().map(|(&id, entry)| (id, (entry.owner_handle, entry.window))).collect()
            };
            let (parent_map, window_map) = {
                let views = support::lock_or_recover!(host.ui_state.views);
                let parents = views.iter().map(|(&h, e)| (h, e.parent)).collect::<HashMap<_, _>>();
                let windows = views.iter().map(|(&h, e)| (h, e.window)).collect::<HashMap<_, _>>();
                (parents, windows)
            };
            let belongs_to_removed = |mut handle: u64| -> bool {
                for _ in 0..512 {
                    guard_if!(removed_set.contains(&handle), true);
                    match parent_map.get(&handle).copied().flatten() {
                        Some(parent) if parent != 0 => handle = parent, _ => return false,
                    }
                }
                false
            };
            let owner_of = |handler: u64| -> u64 {
                target_snapshot.get(&handler).map(|&(owner, _)| owner).unwrap_or(handler)
            };
            let lost_focused = focused.and_then(|handler| {
                let owner = owner_of(handler);
                belongs_to_removed(owner).then_some((handler, owner))
            });
            let lost_window = lost_focused.and_then(|(handler, owner)| {
                    target_snapshot.get(&handler).map(|&(_, window)| window).or_else(|| window_map.get(&owner).copied())
                }).or_else(|| handles.iter().find_map(|handle| window_map.get(handle).copied()));
            for handle in handles {
                let removed = {
                    let mut views = support::lock_or_recover!(host.ui_state.views);
                    views.remove(&handle)
                };
                if_some!(entry = removed, let _ = super::android_api::remove_from_parent(env, entry.view.as_obj()););
                support::lock_or_recover!(host.ui_state.rich_edits).remove(&handle);
                let tooltip_callback = support::lock_or_recover!(host.ui_state.tooltip_callbacks).remove(&handle);
                if_some!(callback_id = tooltip_callback, host.unregister_callback(callback_id););
            }
            {
                let mut targets = support::lock_or_recover!(host.ui_state.focus_targets);
                targets.retain(|&id, entry| {
                    !removed_set.contains(&id) && !belongs_to_removed(entry.owner_handle)
                });
            }
            {
                let mut focus = support::lock_or_recover!(host.ui_state.focus);
                focus.last_focused_by_window.retain(|_, target| {
                    let owner = owner_of(*target);
                    !removed_set.contains(target) && !belongs_to_removed(owner)
                });
                focus.pending_focus.retain(|handle, _| !belongs_to_removed(*handle));
                if let Some((lost, _)) = lost_focused {
                    when!(focus.focused_handle == Some(lost), focus.focused_handle = None;);
                }
            }
            if lost_focused.is_some() {
                let restored = lost_window.filter(|window| *window != 0)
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
        if_ok!(cache = self.measure_cache.lock(), guard_if!(let Some(&size) = cache.get(&handle), Ok(size)););
        let view = self.view_ref(handle).ok_or_else(|| format!("measureViewPx: unknown handle {handle}"))?;
        let size = self.call_ui(move |env, host| {
            if env.is_same_object(&view, &host.content).unwrap_or(false)
            {
                let width = ret_int(jcall!(env, &view, "android/view/View", "getWidth", "()I", &[])?)?;
                let height = ret_int(jcall!(env, &view, "android/view/View", "getHeight", "()I", &[])?)?;
                return Ok((width, height));
            }
            // MeasureSpec.makeMeasureSpec(0, UNSPECIFIED) == 0
            jcall!(env, &view, "android/view/View", "measure", "(II)V", &[JValue::Int(0), JValue::Int(0)])?;
            let width = ret_int(jcall!(env, &view, "android/view/View", "getMeasuredWidth", "()I", &[])?)?;
            let height = ret_int(jcall!(env, &view, "android/view/View", "getMeasuredHeight", "()I", &[])?)?;
            let _ = jcall!(env, &view, "android/view/View", "requestLayout", "()V", &[]);
            Ok((width, height))
        })?;
        if_ok!(mut cache = self.measure_cache.lock(), cache.insert(handle, size););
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

struct HostRegistry { current: u64, runtimes: HashMap<u64, Arc<HostRuntime>>, }

static REGISTRY: Mutex<Option<HostRegistry>> = Mutex::new(None);
static NEXT_SESSION: AtomicU64 = AtomicU64::new(1);

thread_local! {
    static CORE_SESSION: Cell<u64> = const { Cell::new(0) };
}

fn with_registry<R>(f: impl FnOnce(&mut HostRegistry) -> R) -> R {
    let mut slot = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
    let registry = slot.get_or_insert_with(|| HostRegistry { current: 0, runtimes: HashMap::new(), });
    f(registry)
}

pub(super) fn set_core_session(session: u64) { CORE_SESSION.with(|slot| slot.set(session)); }

pub(super) fn current_core_session() -> u64 { CORE_SESSION.with(Cell::get) }

pub(super) fn runtime_for_session(session: u64) -> Option<Arc<HostRuntime>> {
    guard_if!(session == 0, None);
    with_registry(|registry| registry.runtimes.get(&session).cloned())
}

fn active_runtime_for_callback(session: u64) -> Option<Arc<HostRuntime>> {
    guard_if!(session == 0, None);
    with_registry(|registry| {
        if registry.current == session { registry.runtimes.get(&session).cloned() } else { None }
    })
}

pub(super) fn current_core_host() -> Option<Arc<HostRuntime>> { runtime_for_session(current_core_session()) }

fn read_view_config(env: &mut JNIEnv, activity: &GlobalRef, density: f32) -> (i64, i64, f32, f32, f32) {
    let defaults = (300i64, 400i64, (8.0f32 * density).max(1.0), 50.0f32 * density, 8000.0f32 * density);
    let config = jcall_static!(env, "android/view/ViewConfiguration",
        "get", "(Landroid/content/Context;)Landroid/view/ViewConfiguration;", &[JValue::Object(activity.as_obj())])
    .and_then(ret_object);
    guard_ok_ret!(config = config, defaults);
    guard_if!(config.is_null(), defaults);
    let get_i = |env: &mut JNIEnv, name: &'static str, fallback: i64| -> i64 {
        jcall!(env, &config, "android/view/ViewConfiguration", name, "()I", &[]).and_then(ret_int).map(|v| v as i64)
            .unwrap_or(fallback)
    };
    (get_i(env, "getDoubleTapTimeout", defaults.0), get_i(env, "getLongPressTimeout", defaults.1),
        get_i(env, "getScaledTouchSlop", defaults.2.round() as i64) as f32,
        get_i(env, "getScaledMinimumFlingVelocity", defaults.3.round() as i64) as f32,
        get_i(env, "getScaledMaximumFlingVelocity", defaults.4.round() as i64) as f32)
}

fn unpack_size(packed: jlong) -> (i32, i32) {
    let bits = packed as u64;
    ((bits >> 32) as u32 as i32, bits as u32 as i32)
}

/// Initialize the bridge from the harness's fixed `nativeStart` entry point.
/// Runs on the Java UI thread inside the native call.
pub(super) fn init(env: &mut JNIEnv, activity_ui: &JObject) -> Result<u64, String> {
    let vm = env.get_java_vm().map_err(|e| format!("get_java_vm failed: {e}"))?;
    let host_class = "dev/rsfusion/android/host/AndroidHost";

    let activity = ret_object(jcall!(env, activity_ui, host_class, "getActivity", "()Landroid/app/Activity;", &[])?)?;
    let activity = global_ref(env, &activity)?;
    let root = ret_object(jcall!(env, activity_ui, host_class, "getRootView", "()Landroid/widget/FrameLayout;", &[])?)?;
    let root = global_ref(env, &root)?;
    let content = ret_object(jcall!(env, activity_ui, host_class,
        "getContentView", "()Landroid/widget/FrameLayout;", &[])?)?;
    let content = global_ref(env, &content)?;

    let android_theme = super::theme::resolve_theme(env, activity.as_obj())?;
    // Apply the resolved background to the root/content containers now that
    // the platform theme is known. Use initialBackground parity.
    let bg = android_theme.background;
    let _ = jcall!(env, root.as_obj(), "android/view/View", "setBackgroundColor", "(I)V", &[JValue::Int(bg)]);
    let _ = jcall!(env, content.as_obj(), "android/view/View", "setBackgroundColor", "(I)V", &[JValue::Int(bg)]);

    let content_packed = ret_long(jcall!(env, activity_ui, host_class, "getContentSizePx", "()J", &[])?)?;
    let (content_w, content_h) = unpack_size(content_packed);
    let content_px = (content_w > 0 && content_h > 0).then_some((content_w, content_h));

    let snapshot = ret_bool(jcall!(env, activity_ui, host_class, "isSnapshotMode", "()Z", &[])?)?;
    let accessibility_active = local_frame(env, |env| -> Result<bool, String> {
        ret_bool(jcall!(env, activity_ui, host_class, "isAccessibilityActive", "()Z", &[])?)
    }).unwrap_or(false);

    let session = NEXT_SESSION.fetch_add(1, Ordering::SeqCst);
    let result = jcall!(env, activity_ui, host_class, "setSessionId", "(J)V", &[JValue::Long(session as jlong)])?;
    ret_void(result)?;

    let ui = env.new_global_ref(activity_ui).map_err(|err| format!("new_global_ref failed: {err}"))?;

    let (double_tap_timeout_ms, long_press_timeout_ms, touch_slop_px, min_fling_velocity, max_fling_velocity) =
        read_view_config(env, &activity, android_theme.density);
    let runtime = Arc::new(HostRuntime {
        vm, ui, activity, root, content, density: android_theme.density, theme: android_theme.theme.clone(),
        android_theme, shared: Arc::new(SharedState::new(content_px)), session, snapshot,
        ui_state: UiRuntime::default(), main_window_handle: AtomicU64::new(0), double_tap_timeout_ms,
        long_press_timeout_ms, touch_slop_px, min_fling_velocity, max_fling_velocity,
        accessibility_active: AtomicBool::new(accessibility_active), measure_cache: Mutex::new(HashMap::new()),
        ui_tasks: Mutex::new(HashMap::new()), next_task_id: AtomicU64::new(1), callbacks: Mutex::new(HashMap::new()),
        next_callback_id: AtomicU64::new(1),
    });
    let previous = with_registry(|registry| {
        let previous = if registry.current != 0 { registry.runtimes.get(&registry.current).cloned() } else { None };
        registry.runtimes.insert(session, Arc::clone(&runtime));
        registry.current = session;
        previous
    });
    if let Some(previous) = previous {
        if previous.session != session {
            support::log_warn(&format!(
                "Android host re-initialized: session {session} replaces {}; requesting previous core stop",
                previous.session));
            previous.shared.request_quit();
        }
    }
    support::log_info(&format!("bridge initialized session={session} density={} dark={} content={content_px:?}",
        runtime.density, runtime.theme.dark));
    Ok(session)
}

pub(super) fn remove_session(session: u64) {
    guard_if!(session == 0);
    with_registry(|registry| {
        registry.runtimes.remove(&session);
        when!(registry.current == session, registry.current = 0;);
    });
}

pub(super) fn finish_session(session: u64) {
    guard_if!(session == 0);
    // Keep the session registered while finish_host runs so the UI task
    // trampoline (nativeOnEvent -> active_runtime_for_callback) can still
    // resolve this runtime. Only then remove it.
    let runtime = with_registry(|registry| registry.runtimes.get(&session).cloned());
    if let Some(runtime) = runtime {
        runtime.shared.mark_finished();
        if_err!(err = runtime.finish_host(),
            support::log_warn(&format!("finishHost during session teardown failed: {err}")););
    }
    remove_session(session);
}

// ---- Java -> Rust callbacks (called on the Java UI thread, non-blocking) ----

pub(super) fn handle_content_resized(session: u64, width: i32, height: i32) {
    if_some!(host = active_runtime_for_callback(session), host.shared.push_resize(width, height););
}

pub(super) fn request_quit_from_java(session: u64) {
    if_some!(host = active_runtime_for_callback(session), host.shared.request_quit(););
}

pub(super) fn current_theme() -> crate::theme::Theme {
    current_core_host().map(|host| host.theme.clone()).unwrap_or_else(crate::theme::Theme::light)
}

fn parse_selection_text(text: Option<&str>) -> Vec<usize> {
    text.unwrap_or("").split(',').filter_map(|part| part.trim().parse::<usize>().ok()).collect()
}

fn mouse_button(code: i32) -> crate::input::MouseButton {
    match code {
        1 => crate::input::MouseButton::Right, 2 => crate::input::MouseButton::Middle,
        3 => crate::input::MouseButton::Other, _ => crate::input::MouseButton::Left,
    }
}

macro_rules! key_codes {
    ($($code:literal => $key:ident),* $(,)?) => {
        fn decode_key_id(id: i32) -> Option<crate::shortcut::Key> {
            use crate::shortcut::Key;
            Some(match id {
                $( $code => Key::$key, )*
                n if n >= 1000 => Key::Char(char::from_u32((n - 1000) as u32)?),
                _ => return None,
            })
        }
    };
}
key_codes! {
    0 => Enter, 1 => Tab, 2 => Backspace, 3 => Delete, 4 => Escape, 5 => Left, 6 => Right, 7 => Up,
    8 => Down, 9 => Home, 10 => End, 11 => PageUp, 12 => PageDown, 13 => Insert, 14 => F1, 15 => F2,
    16 => F3, 17 => F4, 18 => F5, 19 => F6, 20 => F7, 21 => F8, 22 => F9, 23 => F10, 24 => F11, 25 => F12,
}

fn input_modifiers(bits: i64) -> crate::input::InputModifiers {
    crate::input::InputModifiers {
        ctrl: bits & 1 != 0, shift: bits & 2 != 0, alt: bits & 4 != 0, meta: bits & 8 != 0,
    }
}

fn parse_wheel(text: Option<&str>, x: i32, y: i32) -> crate::input::InputEvent {
    let mut delta_x = 0i32;
    let mut delta_y = 0i32;
    if let Some(text) = text {
        let mut parts = text.split(',');
        delta_x = parts.next().and_then(|part| part.trim().parse::<i32>().ok()).unwrap_or(0);
        delta_y = parts.next().and_then(|part| part.trim().parse::<i32>().ok()).unwrap_or(0);
    }
    crate::input::InputEvent::Wheel {
        x, y, delta_x, delta_y,
    }
}

pub(super) fn handle_event(session: u64, handle: u64, code: i32, int_arg: i32, long_arg: i64, double_arg: f64,
    text: Option<String>) {
    guard_some!(host = active_runtime_for_callback(session));
    dispatch_event(None, &host, handle, code, int_arg, long_arg, double_arg, text);
}

pub(super) fn handle_event_with_env(env: &mut JNIEnv, session: u64, handle: u64, code: i32, int_arg: i32, long_arg: i64,
    double_arg: f64, text: Option<String>) {
    guard_some!(host = active_runtime_for_callback(session));
    dispatch_event(Some(env), &host, handle, code, int_arg, long_arg, double_arg, text);
}

fn with_optional_env<F>(host: &Arc<HostRuntime>, env: Option<&mut JNIEnv>, f: F)
where
    F: FnOnce(&mut JNIEnv, &HostRuntime), {
    if let Some(env) = env {
        local_frame(env, |env| f(env, host));
    } else if let Ok(mut env) = host.vm.get_env() {
        local_frame(&mut env, |env| f(env, host));
    }
}

fn clear_consumed_shortcuts(host: &HostRuntime) { support::lock_or_recover!(host.ui_state.shortcuts).consumed.clear(); }

macro_rules! push_event_ret {
    ($host:expr, $event:expr) => {{ $host.shared.push_event($event); return; }};
}

fn dispatch_event(env: Option<&mut JNIEnv>, host: &Arc<HostRuntime>, handle: u64, code: i32, int_arg: i32,
    long_arg: i64, double_arg: f64, text: Option<String>) {
    match code {
        EVENT_UI_TASK => {
            host.run_ui_task_from_event(long_arg as u64, env);
            return;
        }
        EVENT_UI_CALLBACK => {
            host.invoke_ui_callback_from_event(handle, int_arg, long_arg, double_arg, text, env);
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
            with_optional_env(host, env, |env, host| {
                host.dismiss_all_dialogs(env);
                clear_consumed_shortcuts(host);
            });
            super::dialogs::handle_destroy(host);
            return;
        }
        EVENT_CLEAR_KEYS => {
            clear_consumed_shortcuts(host);
            return;
        }
        EVENT_FOCUS_CHECK => {
            with_optional_env(host, env, |env, host| {
                apply_pending_focus_for_window(env, host, None);
                ensure_focused_visible(env, host);
            });
            return;
        }
        EVENT_ACCESSIBILITY_STATE => {
            let active = int_arg != 0;
            host.accessibility_active.store(active, Ordering::Release);
            host.shared.push_event(NativeEvent::AccessibilityStateChanged(active));
            return;
        }
        EVENT_FOCUS_CHANGED => {
            with_optional_env(host, env, |env, host| handle_focus_changed(env, host, handle, int_arg != 0));
            host.shared.push_event(NativeEvent::FocusChanged(handle, int_arg != 0));
            return;
        }
        EVENT_SLIDER_PROGRESS => push_event_ret!(host, NativeEvent::SliderProgress(handle, int_arg, long_arg != 0)),
        EVENT_TOUCH => {
            let packed = long_arg as u64;
            let x = f32::from_bits((packed >> 32) as u32) as f64;
            let y = f32::from_bits(packed as u32) as f64;
            host.shared.push_event(NativeEvent::Touch(handle, int_arg, x, y, double_arg as i64));
            return;
        }
        EVENT_A11Y_ACTION => push_event_ret!(host, NativeEvent::GridAccessibility(handle, long_arg as i32, int_arg)),
        EVENT_CANVAS_FRAME_REJECTED => push_event_ret!(host, NativeEvent::CanvasFrameRejected(handle, int_arg != 0)),
        EVENT_CANVAS_FRAME_DRAWN => push_event_ret!(host, NativeEvent::CanvasFrameDrawn(handle)),
        EVENT_EDITOR_ACTION => push_event_ret!(host, NativeEvent::EditorAction(handle, int_arg)),
        EVENT_COMBO_SELECTED => push_event_ret!(host, NativeEvent::ComboSelected(handle, int_arg.max(0) as usize)),
        EVENT_GRID_SCROLL => {
            let h = text.as_deref().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
            push_event_ret!(host, NativeEvent::GridScroll(handle, int_arg, long_arg as i32, h, double_arg as f32));
        }
        _ => {}
    }
    if code == EVENT_TEXT_CHANGED && support::lock_or_recover!(host.ui_state.suppressed_text).contains(&handle)
    {
        return;
    }
    if code == EVENT_TEXT_CHANGED {
        if let Some(rich) = support::lock_or_recover!(host.ui_state.rich_edits).get_mut(&handle) {
            rich.user_edited = true;
            rich.initial_reset_pending = false;
            rich.generation = rich.generation.wrapping_add(1);
        }
    }
    let input_event = |input| NativeEvent::Input(handle, input);
    let event = match code {
        EVENT_CLICKED => NativeEvent::Click(handle),
        EVENT_TEXT_CHANGED => NativeEvent::TextChanged(handle, text.unwrap_or_default()), EVENT_SELECTION_CHANGED => {
            NativeEvent::SelectionChanged(handle, parse_selection_text(text.as_deref()))
        }
        EVENT_CHECK_TOGGLED => NativeEvent::CheckToggled(handle, int_arg != 0),
        EVENT_VALUE_CHANGED => NativeEvent::ValueChanged(handle, long_arg),
        EVENT_VALUE_CHANGED_FLOAT => NativeEvent::ValueChangedFloat(handle, double_arg),
        EVENT_TAB_CHANGED => NativeEvent::TabChanged(handle, int_arg.max(0) as usize),
        EVENT_ROW_CLICKED => NativeEvent::RowClicked(handle, int_arg.max(0) as usize),
        EVENT_ROW_DOUBLE_CLICKED => NativeEvent::RowDoubleClicked(handle, int_arg.max(0) as usize),
        EVENT_ROW_RIGHT_CLICKED => NativeEvent::RowRightClicked(handle, int_arg.max(0) as usize),
        EVENT_HEADER_CLICKED => NativeEvent::HeaderClicked(handle, int_arg.max(0) as usize),
        EVENT_INPUT_MOUSE_DOWN => input_event(crate::input::InputEvent::MouseDown {
            x: int_arg, y: long_arg as i32, button: mouse_button(double_arg.round() as i32),
        }), EVENT_INPUT_MOUSE_UP => input_event(crate::input::InputEvent::MouseUp {
            x: int_arg, y: long_arg as i32, button: mouse_button(double_arg.round() as i32),
        }), EVENT_INPUT_MOUSE_MOVE => input_event(crate::input::InputEvent::MouseMove {
            x: int_arg, y: long_arg as i32,
        }), EVENT_INPUT_MOUSE_ENTER => input_event(crate::input::InputEvent::MouseEnter),
        EVENT_INPUT_MOUSE_LEAVE => input_event(crate::input::InputEvent::MouseLeave),
        EVENT_INPUT_WHEEL => input_event(parse_wheel(text.as_deref(), int_arg, long_arg as i32)), EVENT_INPUT_KEY => {
            let Some(key) = decode_key_id(int_arg) else {
                support::log_warn(&format!("unknown Android input key id {int_arg}"));
                return;
            };
            let modifiers = input_modifiers(long_arg);
            input_event(crate::input::InputEvent::Key(crate::input::KeyEvent {
                key, modifiers, text: text.unwrap_or_default(), repeat: long_arg & 0x100 != 0,
            }))
        }
        EVENT_INPUT_TEXT => input_event(crate::input::InputEvent::Text(text.unwrap_or_default())),
        EVENT_INPUT_PREEDIT => input_event(crate::input::InputEvent::Preedit {
            text: text.unwrap_or_default(), cursor: (int_arg >= 0).then_some(int_arg as usize),
        }), EVENT_INPUT_FOCUS => input_event(crate::input::InputEvent::Focus(int_arg != 0)),
        EVENT_OPEN_URL => NativeEvent::OpenUrl(text.unwrap_or_default()), EVENT_CONTEXT_MENU_REQUEST => {
            let row = (int_arg >= 0).then_some(int_arg as usize);
            let (x, y) = match text.as_deref().and_then(|t| t.split_once(',')) {
                Some((x, y)) => (x.trim().parse::<i32>().ok(), y.trim().parse::<i32>().ok()), None => (None, None),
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
        let targets = support::lock_or_recover!(host.ui_state.focus_targets);
        targets.get(&id).map(|entry| (entry.owner_handle, entry.window))
    };
    guard_if!(let Some(identity) = target, identity);
    let window = {
        let views = support::lock_or_recover!(host.ui_state.views);
        views.get(&id).map(|entry| entry.window).unwrap_or(0)
    };
    (id, window)
}

fn handle_focus_changed(env: &mut JNIEnv, host: &HostRuntime, handle: u64, has_focus: bool) {
    let (_, window) = focus_identity(host, handle);
    {
        let mut focus = support::lock_or_recover!(host.ui_state.focus);
        if has_focus {
            focus.focused_handle = Some(handle);
            when!(window != 0, focus.last_focused_by_window.insert(window, handle););
        } else if focus.focused_handle == Some(handle) {
            // Keep last_focused_by_window so a closing dialog can restore focus.
            focus.focused_handle = None;
        }
    }
    if has_focus {
        if let Some(rich) = support::lock_or_recover!(host.ui_state.rich_edits).get_mut(&handle)
        {
            rich.initial_reset_pending = false;
            rich.generation = rich.generation.wrapping_add(1);
        }
    }
    host.request_focus_check(env);
}

fn view_window(host: &HostRuntime, handle: u64) -> u64 {
    let views = support::lock_or_recover!(host.ui_state.views);
    views.get(&handle).map(|entry| entry.window).unwrap_or(0)
}

pub(super) fn register_focus_target(host: &HostRuntime, handle: u64, target: GlobalRef) {
    let window = view_window(host, handle);
    support::lock_or_recover!(host.ui_state.focus_targets).insert(handle,
        FocusTarget { view: target, owner_handle: handle, window });
}

static NEXT_SYNTHETIC_FOCUS_ID: AtomicU64 = AtomicU64::new(1u64 << 61);

pub(super) fn register_focus_view(host: &HostRuntime, owner_handle: u64, view: GlobalRef) -> u64 {
    let window = view_window(host, owner_handle);
    let id = NEXT_SYNTHETIC_FOCUS_ID.fetch_add(1, Ordering::SeqCst);
    support::lock_or_recover!(host.ui_state.focus_targets).insert(id, FocusTarget { view, owner_handle, window });
    id
}

pub(super) fn unregister_focus_target(host: &HostRuntime, id: u64) {
    guard_if!(id == 0);
    support::lock_or_recover!(host.ui_state.focus_targets).remove(&id);
    let mut focus = support::lock_or_recover!(host.ui_state.focus);
    when!(focus.focused_handle == Some(id), focus.focused_handle = None;);
    focus.last_focused_by_window.retain(|_, target| *target != id);
}

pub(super) fn remove_focus_target(host: &HostRuntime, handle: u64) {
    support::lock_or_recover!(host.ui_state.focus_targets).remove(&handle);
}

fn focus_target_ref(host: &HostRuntime, handle: u64) -> Option<GlobalRef> {
    if let Some(target) = support::lock_or_recover!(host.ui_state.focus_targets).get(&handle)
        .map(|entry| entry.view.clone())
    {
        return Some(target);
    }
    host.view_ref(handle)
}

pub(super) fn has_pending_focus(host: &HostRuntime, handle: u64) -> bool {
    support::lock_or_recover!(host.ui_state.focus).pending_focus.contains_key(&handle)
}

fn walk_views_contains(views: &HashMap<u64, super::runtime::ViewEntry>, start: u64, ancestor: u64) -> bool {
    let mut current = start;
    for _ in 0..512 {
        guard_if!(current == ancestor, true);
        guard_some_ret!(entry = views.get(&current), break);
        match entry.parent { Some(parent) if parent != 0 => current = parent, _ => break, }
    }
    false
}

pub(super) fn pending_focus_within(host: &HostRuntime, ancestor: u64) -> bool {
    guard_if!(ancestor == 0, false);
    let owners: Vec<u64> = support::lock_or_recover!(host.ui_state.focus).pending_focus.keys()
        .map(|&handle| focus_identity(host, handle).0).collect();
    let views = support::lock_or_recover!(host.ui_state.views);
    owners.into_iter().any(|owner| walk_views_contains(&views, owner, ancestor))
}

pub(super) fn focused_owner_within(host: &HostRuntime, ancestor: u64) -> Option<u64> {
    guard_if!(ancestor == 0, None);
    let focused = support::lock_or_recover!(host.ui_state.focus).focused_handle?;
    let owner = focus_identity(host, focused).0;
    guard_if!(owner == ancestor, Some(owner));
    let views = support::lock_or_recover!(host.ui_state.views);
    walk_views_contains(&views, owner, ancestor).then_some(owner)
}

pub(super) fn focus_within(host: &HostRuntime, ancestor: u64) -> bool { focused_owner_within(host, ancestor).is_some() }

fn set_target_focusable(env: &mut JNIEnv, target: &JObject<'_>) {
    let _ = api::view_set_bool(env, target, "setFocusable", true);
    let _ = api::view_set_bool(env, target, "setFocusableInTouchMode", true);
}

fn show_keyboard_for_target(env: &mut JNIEnv, host: &HostRuntime, target: &GlobalRef) {
    if class_is(env, target.as_obj(), "android/widget/EditText") {
        let post_target = target.clone();
        let _ = host.post_ui_delayed(0, move |env, host| {
            let attached = api::j_bool!(env, post_target.as_obj(), "android/view/View", "isAttachedToWindow", "()Z",
                &[]).unwrap_or(false);
            let focused = api::j_bool!(env, post_target.as_obj(), "android/view/View", "hasFocus", "()Z", &[])
            .unwrap_or(false);
            when!(attached && focused, api::show_soft_keyboard(env, host, post_target.as_obj()););
            Ok(())
        });
    } else if class_is(env, target.as_obj(), "dev/rsfusion/android/host/NativeCanvasView") {
        let _ = jcall!(env, target.as_obj(), "dev/rsfusion/android/host/NativeCanvasView",
            "showSoftKeyboard", "()V", &[]);
    }
}

fn hide_keyboard_for_target(env: &mut JNIEnv, host: &HostRuntime, target: &JObject<'_>) {
    if class_is(env, target, "android/widget/EditText") {
        api::hide_soft_keyboard(env, host, target);
    } else if class_is(env, target, "dev/rsfusion/android/host/NativeCanvasView") {
        let _ = jcall!(env, target, "dev/rsfusion/android/host/NativeCanvasView", "hideSoftKeyboard", "()V", &[]);
    }
}

fn retry_pending_focus(host: &HostRuntime, handle: u64, token: u64, attempt: u32) {
    let _ = host.post_ui_delayed(16, move |env, host| {
        attempt_pending_focus(env, host, handle, token, attempt + 1);
        Ok(())
    });
}

fn attempt_pending_focus(env: &mut JNIEnv, host: &HostRuntime, handle: u64, token: u64, attempt: u32) {
    let still_pending = support::lock_or_recover!(host.ui_state.focus).pending_focus.get(&handle)
        .copied() == Some(token);
    guard_if!(!still_pending);
    let Some(target) = focus_target_ref(host, handle) else {
        let mut focus = support::lock_or_recover!(host.ui_state.focus);
        when!(focus.pending_focus.get(&handle).copied() == Some(token), focus.pending_focus.remove(&handle););
        return;
    };
    guard_if!(!api::view_get_bool(env, &target, "isAttachedToWindow").unwrap_or(false));
    set_target_focusable(env, &target);
    if !api::view_get_bool(env, &target, "requestFocus").unwrap_or(false) {
        when!(attempt < 5, retry_pending_focus(host, handle, token, attempt););
        return;
    }
    let sized = api::view_get_i32(env, &target, "getWidth").unwrap_or(0) > 0
        && api::view_get_i32(env, &target, "getHeight").unwrap_or(0) > 0;
    if sized {
        let mut focus = support::lock_or_recover!(host.ui_state.focus);
        when!(focus.pending_focus.get(&handle).copied() == Some(token), focus.pending_focus.remove(&handle););
        drop(focus);
    }
    show_keyboard_for_target(env, host, &target);
    host.request_focus_check(env);
    when!(!sized && attempt < 5, retry_pending_focus(host, handle, token, attempt););
}

pub(super) fn request_widget_focus(host: &Arc<HostRuntime>, handle: u64) {
    let token = NEXT_FOCUS_TOKEN.fetch_add(1, Ordering::SeqCst).max(1);
    {
        let mut focus = support::lock_or_recover!(host.ui_state.focus);
        focus.pending_focus.insert(handle, token);
    }
    let _ = host.post_ui(move |env, host| {
        attempt_pending_focus(env, host, handle, token, 0);
        Ok(())
    });
}

pub(super) fn clear_widget_focus(host: &Arc<HostRuntime>, handle: u64) {
    {
        let mut focus = support::lock_or_recover!(host.ui_state.focus);
        focus.pending_focus.remove(&handle);
    }
    let _ = host.post_ui(move |env, host| {
        clear_focus_handle_ui(env, host, handle, true);
        Ok(())
    });
}

fn clear_focus_handle_ui(env: &mut JNIEnv, host: &HostRuntime, handle: u64, clear_saved: bool) {
    {
        let mut focus = support::lock_or_recover!(host.ui_state.focus);
        focus.pending_focus.remove(&handle);
        when!(focus.focused_handle == Some(handle), focus.focused_handle = None;);
    }
    if let Some(target) = focus_target_ref(host, handle) {
        if api::view_get_bool(env, &target, "hasFocus").unwrap_or(false) {
            hide_keyboard_for_target(env, host, &target);
            let _ = api::j_void!(env, &target, "android/view/View", "clearFocus", "()V", &[]);
        }
        if clear_saved {
            let mut focus = support::lock_or_recover!(host.ui_state.focus);
            let remove_windows: Vec<u64> = focus.last_focused_by_window.iter().filter_map(|(&window, &saved)| {
                    (saved == handle || focus_target_ref(host, saved).is_some_and(|saved_view| {
                            env.is_same_object(saved_view.as_obj(), target.as_obj()).unwrap_or(false)
                        })).then_some(window)
                }).collect();
            remove_windows.into_iter().for_each(|window| { focus.last_focused_by_window.remove(&window); });
        }
    }
    host.request_focus_check(env);
}

pub(super) fn clear_focus_now(env: &mut JNIEnv, host: &HostRuntime, handle: u64) {
    clear_focus_handle_ui(env, host, handle, true);
}

pub(super) fn apply_pending_focus_for_window(env: &mut JNIEnv, host: &HostRuntime, window: Option<u64>) {
    let pending: Vec<(u64, u64)> = {
        let focus = support::lock_or_recover!(host.ui_state.focus);
        focus.pending_focus.iter().map(|(&h, &t)| (h, t)).collect()
    };
    guard_if!(pending.is_empty());
    let window_of: HashMap<u64, u64> = {
        let views = support::lock_or_recover!(host.ui_state.views);
        views.iter().map(|(&h, e)| (h, e.window)).collect()
    };
    for (handle, token) in pending {
        if let Some(wanted) = window {
            guard_if!(window_of.get(&handle).copied() != Some(wanted), continue);
        } else if !window_of.contains_key(&handle) {
            continue;
        }
        attempt_pending_focus(env, host, handle, token, 0);
    }
}

pub(super) fn clear_pending_focus_for_window(host: &HostRuntime, window: u64) {
    guard_if!(window == 0);
    let handles: Vec<u64> = {
        let views = support::lock_or_recover!(host.ui_state.views);
        views.iter().filter(|(_, entry)| entry.window == window).map(|(&handle, _)| handle).collect()
    };
    let mut focus = support::lock_or_recover!(host.ui_state.focus);
    handles.into_iter().for_each(|handle| { focus.pending_focus.remove(&handle); });
    focus.last_focused_by_window.remove(&window);
}

fn find_focus_handle_for_view(host: &HostRuntime, env: &mut JNIEnv, view: &JObject) -> Option<u64> {
    let targets: Vec<(u64, GlobalRef)> = {
        let map = support::lock_or_recover!(host.ui_state.focus_targets);
        map.iter().map(|(&id, entry)| (id, entry.view.clone())).collect()
    };
    for (id, candidate) in targets {
        if env.is_same_object(candidate.as_obj(), view).unwrap_or(false)
        {
            return Some(id);
        }
    }
    let views: Vec<(u64, GlobalRef)> = {
        let map = support::lock_or_recover!(host.ui_state.views);
        map.iter().map(|(&id, entry)| (id, entry.view.clone())).collect()
    };
    for (id, candidate) in views {
        if env.is_same_object(candidate.as_obj(), view).unwrap_or(false)
        {
            return Some(id);
        }
    }
    None
}

fn view_belongs_to_root(env: &mut JNIEnv, view: &JObject, root: &JObject) -> bool {
    guard_ok!(mut current = env.new_local_ref(view));
    for _ in 0..512 {
        if env.is_same_object(&current, root).unwrap_or(false)
        {
            return true;
        }
        let Ok(parent) = jcall!(env, &current, "android/view/View", "getParent", "()Landroid/view/ViewParent;", &[])
        .and_then(ret_object) else {
            return false;
        };
        guard_if!(parent.is_null() || !class_is(env, &parent, "android/view/View"), false);
        let _ = env.delete_local_ref(current);
        current = parent;
    }
    false
}

fn restore_window_focus(env: &mut JNIEnv, host: &HostRuntime, window: u64) -> bool {
    let Some(handle) = ({
        let focus = support::lock_or_recover!(host.ui_state.focus);
        focus.last_focused_by_window.get(&window).copied()
    }) else {
        return false;
    };
    let (owner, target_window) = focus_identity(host, handle);
    let _ = owner;
    if target_window != 0 && target_window != window {
        support::lock_or_recover!(host.ui_state.focus).last_focused_by_window.remove(&window);
        return false;
    }
    let Some(target) = focus_target_ref(host, handle) else {
        support::lock_or_recover!(host.ui_state.focus).last_focused_by_window.remove(&window);
        return false;
    };
    let usable = api::j_bool!(env, &target, "android/view/View", "isAttachedToWindow", "()Z", &[]).unwrap_or(false)
        && api::j_bool!(env, &target, "android/view/View", "isShown", "()Z", &[]).unwrap_or(false)
        && api::j_bool!(env, &target, "android/view/View", "isEnabled", "()Z", &[]).unwrap_or(false);
    if !usable {
        support::lock_or_recover!(host.ui_state.focus).last_focused_by_window.remove(&window);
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
            let views = support::lock_or_recover!(host.ui_state.views);
            views.get(&window).map(|entry| entry.view.clone())
        };
        view
    };
    if let Some(window_root) = window_root {
        let current = api::j_obj!(env, window_root.as_obj(), "android/view/View", "getRootView", "()Landroid/view/View;",
            &[]).ok().filter(|root_view| !root_view.is_null()).and_then(|root_view| {
            api::j_obj!(env, &root_view, "android/view/View", "findFocus", "()Landroid/view/View;", &[]).ok()
        }).filter(|current| !current.is_null());
        if let Some(current) = current {
            let is_target = env.is_same_object(&current, target.as_obj()).unwrap_or(false);
            let is_root = env.is_same_object(&current, host.root.as_obj()).unwrap_or(false);
            let focused_now = api::j_bool!(env, &current, "android/view/View", "isFocused", "()Z", &[])
                .unwrap_or(false);
            if !is_target && !is_root && focused_now && view_belongs_to_root(env, &current, window_root.as_obj())
            {
                let new_handle = if let Some(existing) = find_focus_handle_for_view(host, env, &current)
                {
                    Some(existing)
                } else {
                    env.new_global_ref(&current).ok().map(|view| register_focus_view(host, window, view))
                };
                if let Some(new_handle) = new_handle {
                    let mut focus = support::lock_or_recover!(host.ui_state.focus);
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
    let focused = api::j_bool!(env, &target, "android/view/View", "requestFocus", "()Z", &[]).unwrap_or(false);
    if focused {
        {
            let mut focus = support::lock_or_recover!(host.ui_state.focus);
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
        let mut focus = support::lock_or_recover!(host.ui_state.focus);
        focus.focused_handle = None;
        let main = host.main_window_handle.load(Ordering::SeqCst);
        when!(main != 0, focus.last_focused_by_window.remove(&main););
    }
    let root = host.root.clone();
    let _ = api::view_set_bool(env, root.as_obj(), "setFocusable", true);
    let _ = api::view_set_bool(env, root.as_obj(), "setFocusableInTouchMode", true);
    let _ = api::view_get_bool(env, root.as_obj(), "requestFocus");
    host.request_focus_check(env);
}

pub(super) fn focus_after_window_destroyed(host: &Arc<HostRuntime>, window_handle: u64, previous_handle: u64,
    was_main: bool) {
    clear_pending_focus_for_window(host, window_handle);
    let _ = host.post_ui(move |env, host| {
        if was_main {
            let mut focus = support::lock_or_recover!(host.ui_state.focus);
            focus.focused_handle = None;
            focus.pending_focus.clear();
            host.request_focus_check(env);
            return Ok(());
        }
        guard_if!(previous_handle != 0 && restore_window_focus(env, host, previous_handle), Ok(()));
        {
            let mut focus = support::lock_or_recover!(host.ui_state.focus);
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
        let mut shortcuts = support::lock_or_recover!(host.ui_state.shortcuts);
        let active = !shortcuts.window.is_empty() || !shortcuts.toolbar.is_empty() || !shortcuts.widget.is_empty();
        when!(!active, shortcuts.consumed.clear(););
        active
    };
    let result = host.java_call_core(|env, ui| {
        let value = jcall!(env, ui, "dev/rsfusion/android/host/AndroidHost",
            "setShortcutsActive", "(Z)V", &[JValue::Bool(bool_arg(active))])?;
        ret_void(value)
    });
    if_err!(err = result, support::log_warn(&format!("setShortcutsActive failed: {err}")););
}

pub(super) fn ensure_focused_visible(env: &mut JNIEnv, host: &HostRuntime) {
    let focused = support::lock_or_recover!(host.ui_state.focus).focused_handle;
    let content = &host.content;
    let Some(handle) = focused else {
        let _ = api::view_set_f32(env, content, "setTranslationY", 0.0);
        return;
    };
    guard_some!(view = focus_target_ref(host, handle));
    guard_if!(env.is_same_object(&view, content).unwrap_or(false));
    guard_ok!(left = api::view_get_i32(env, &view, "getLeft"));
    guard_ok!(top = api::view_get_i32(env, &view, "getTop"));
    let left = left as f32 + api::view_get_f32(env, &view, "getTranslationX").unwrap_or(0.0);
    let mut top = top as f32 + api::view_get_f32(env, &view, "getTranslationY").unwrap_or(0.0);
    let width = api::view_get_i32(env, &view, "getWidth").unwrap_or(0) as f32;
    let height = api::view_get_i32(env, &view, "getHeight").unwrap_or(0) as f32;
    let right = left + width;
    let mut bottom = top + height;
    let mut parent = api::view_get_obj(env, &view, "getParent", "()Landroid/view/ViewParent;").ok();
    let mut depth = 0;
    while let Some(parent_obj) = parent {
        guard_if!(parent_obj.is_null());
        guard_if!(env.is_same_object(&parent_obj, content).unwrap_or(false), break);
        guard_if!(!class_is(env, &parent_obj, "android/view/View"));
        let p_top = api::view_get_i32(env, &parent_obj, "getTop").unwrap_or(0) as f32;
        let p_ty = api::view_get_f32(env, &parent_obj, "getTranslationY").unwrap_or(0.0);
        let p_sy = api::view_get_i32(env, &parent_obj, "getScrollY").unwrap_or(0) as f32;
        let dy = p_top + p_ty - p_sy;
        top += dy;
        bottom += dy;
        parent = api::view_get_obj(env, &parent_obj, "getParent", "()Landroid/view/ViewParent;").ok();
        depth += 1;
        guard_if!(depth > 512);
    }
    let _ = (left, right);
    let content_height = api::view_get_i32(env, content, "getHeight").unwrap_or(0) as f32;
    let content_top = api::view_get_i32(env, content, "getTop").unwrap_or(0) as f32;
    let overflow = bottom - content_height;
    let shift = if overflow > 0.0 { overflow.min((content_top + top).max(0.0)) } else { 0.0 };
    let _ = api::view_set_f32(env, content, "setTranslationY", -shift);
}

// ---- Key shortcuts matching on the Java UI thread ---------------------------

fn handle_activity_result(host: &Arc<HostRuntime>, _request_code: i32, _result_code: i32, _uri: Option<String>) {
    super::dialogs::handle_activity_result(host, _request_code, _result_code, _uri);
}

fn key_event_meta_masks(env: &mut JNIEnv) -> (i32, i32, i32, i32) {
    static MASKS: OnceLock<(i32, i32, i32, i32)> = OnceLock::new();
    *MASKS.get_or_init(|| {
        let get = |env: &mut JNIEnv, name: &'static str| -> i32 {
            jget_static!(env, "android/view/KeyEvent", name, "I").and_then(ret_int).unwrap_or(0)
        };
        (get(env, "META_CTRL_MASK"), get(env, "META_SHIFT_MASK"), get(env, "META_ALT_MASK"), get(env, "META_META_MASK"))
    })
}

pub(super) fn key_token_for_test(key_code: i32, unicode: i32) -> Option<String> {
    crate::ports::android_keys::key_token(key_code, unicode)
}

fn keys_equal(a: &str, b: &str) -> bool {
    guard_if!(a == b, true);
    let ach = a.chars().collect::<Vec<_>>();
    let bch = b.chars().collect::<Vec<_>>();
    if ach.len() == 1 && bch.len() == 1 {
        let x = ach[0] as u32;
        let y = bch[0] as u32;
        guard_if!(x < 128 && y < 128, (x as u8).to_ascii_lowercase() == (y as u8).to_ascii_lowercase());
    }
    false
}

fn find_binding(bindings: Option<&Vec<ShortcutBinding>>, key: &str, mods: i32) -> Option<ShortcutBinding> {
    let list = bindings?;
    for binding in list {
        guard_if!(binding.mods == mods && keys_equal(&binding.key, key), Some(binding.clone()));
    }
    None
}

fn is_composing_in_hierarchy(env: &mut JNIEnv, view: &JObject) -> bool {
    guard_ok!(mut current = env.new_local_ref(view));
    for _ in 0..64 {
        if class_is(env, &current, "dev/rsfusion/android/host/NativeCanvasView") {
            if let Ok(value) = jcall!(env, &current, "dev/rsfusion/android/host/NativeCanvasView",
                "isComposing", "()Z", &[]) {
                guard_if!(ret_bool(value).unwrap_or(false), true);
            }
        }
        if class_is(env, &current, "android/widget/TextView") {
            if let Ok(editable) = jcall!(env, &current, "android/widget/TextView",
                "getEditableText", "()Landroid/text/Editable;", &[]) {
                if let Ok(editable) = ret_object(editable) {
                    if !editable.is_null() {
                        let start = jcall_static!(env, "android/view/inputmethod/BaseInputConnection",
                            "getComposingSpanStart", "(Landroid/text/Spannable;)I", &[JValue::Object(&editable)])
                        .and_then(ret_int).unwrap_or(-1);
                        let end = jcall_static!(env, "android/view/inputmethod/BaseInputConnection",
                            "getComposingSpanEnd", "(Landroid/text/Spannable;)I", &[JValue::Object(&editable)])
                        .and_then(ret_int).unwrap_or(-1);
                        guard_if!(start >= 0 && end >= 0, true);
                    }
                }
            }
        }
        if class_is(env, &current, "android/view/ViewGroup") {
            match jcall!(env, &current, "android/view/ViewGroup", "findFocus", "()Landroid/view/View;", &[]) {
                Ok(value) => match ret_object(value) {
                    Ok(child)
                        if !child.is_null() && !env.is_same_object(&child, &current).unwrap_or(false) => {
                        let _ = env.delete_local_ref(current);
                        current = child;
                        continue;
                    }
                    _ => return false,
                }, Err(_) => return false,
            }
        }
        return false;
    }
    false
}

fn with_jni_env<R>(host: &HostRuntime, env: Option<&mut JNIEnv>, f: impl FnOnce(&mut JNIEnv) -> R) -> Option<R> {
    guard_if!(let Some(env) = env, Some(f(env)));
    host.vm.get_env().ok().map(|mut env| f(&mut env))
}

fn find_shortcut_candidate(host: &HostRuntime, window_handle: u64, key: &str, mods: i32) -> Option<ShortcutBinding> {
    let shortcuts = support::lock_or_recover!(host.ui_state.shortcuts);
    guard_if!(shortcuts.window.is_empty() && shortcuts.toolbar.is_empty() && shortcuts.widget.is_empty(), None);
    let focused_handle = {
        let focus = support::lock_or_recover!(host.ui_state.focus);
        focus.focused_handle
    };
    if let Some(focused) = focused_handle {
        let (owner_handle, focused_window) = focus_identity(host, focused);
        if focused_window == window_handle {
            let mut target = owner_handle;
            for _ in 0..512 {
                guard_if!(let Some(binding) = find_binding(shortcuts.widget.get(&target), key, mods), Some(binding));
                let parent = {
                    let views = support::lock_or_recover!(host.ui_state.views);
                    views.get(&target).and_then(|entry| entry.parent)
                };
                match parent { Some(parent) if parent != 0 => target = parent, _ => break, }
            }
        }
    }
    guard_if!(let Some(binding) = find_binding(shortcuts.toolbar.get(&window_handle), key, mods), Some(binding));
    find_binding(shortcuts.window.get(&window_handle), key, mods)
}

fn handle_key_event(host: &HostRuntime, window_handle: u64, key_code: i32, packed: i64, unicode: i32,
    mut env_opt: Option<&mut JNIEnv>) {
    let window_handle = if window_handle == 0 { host.main_window_handle.load(Ordering::SeqCst) } else { window_handle };
    guard_if!(window_handle == 0);
    let action = (packed & 0xff) as i32;
    let repeat = ((packed >> 8) & 0xff) as i32;
    let meta = (packed >> 16) as i32;
    let mut handled = false;
    let mut set_key_handled = false;
    if action == 1 {
        let mut shortcuts = support::lock_or_recover!(host.ui_state.shortcuts);
        handled = shortcuts.consumed.remove(&key_code);
        set_key_handled = handled;
    } else if action == 0 {
        if repeat > 0 {
            let shortcuts = support::lock_or_recover!(host.ui_state.shortcuts);
            handled = shortcuts.consumed.contains(&key_code);
            set_key_handled = handled;
        } else {
            {
                let mut shortcuts = support::lock_or_recover!(host.ui_state.shortcuts);
                shortcuts.consumed.remove(&key_code);
                if shortcuts.window.is_empty() && shortcuts.toolbar.is_empty() && shortcuts.widget.is_empty()
                {
                    return;
                }
            }
            guard_some!(key = key_token_for_test(key_code, unicode));
            let result = with_jni_env(host, env_opt.as_deref_mut(), |env| -> bool {
                let masks = key_event_meta_masks(env);
                let (ctrl_mask, shift_mask, alt_mask, meta_mask) = masks;
                guard_if!((meta & meta_mask) != 0, false);
                let mods = (if (meta & ctrl_mask) != 0 { 1 } else { 0 })| (if (meta & shift_mask) != 0 { 2 } else { 0 })
                    | (if (meta & alt_mask) != 0 { 4 } else { 0 });
                guard_some!(binding = find_shortcut_candidate(host, window_handle, &key, mods));
                let focused_handle = {
                    let focus = support::lock_or_recover!(host.ui_state.focus);
                    focus.focused_handle
                };
                if let Some(focused) = focused_handle {
                    if_some!(target = focus_target_ref(host, focused),
                        guard_if!(is_composing_in_hierarchy(env, target.as_obj()), false););
                }
                {
                    let mut shortcuts = support::lock_or_recover!(host.ui_state.shortcuts);
                    shortcuts.consumed.insert(key_code);
                }
                host.shared.push_event(NativeEvent::ShortcutTriggered(binding.target, binding.menu_action,
                    binding.action));
                true
            });
            handled = result.unwrap_or(false);
            set_key_handled = handled;
        }
    }
    if set_key_handled && handled {
        let _ = with_jni_env(host, env_opt.as_deref_mut(), |env| {
            let _ = jcall!(env, host.ui.as_obj(), "dev/rsfusion/android/host/AndroidHost",
                "setKeyHandled", "(Z)V", &[JValue::Bool(1)]);
        });
    }
}
