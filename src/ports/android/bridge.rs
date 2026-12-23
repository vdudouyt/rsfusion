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
use jni::sys::{jint, jlong};
use jni::{JNIEnv, JavaVM};
use std::cell::Cell;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use super::support;

/// Events posted from the Java UI thread into the Rust core thread.
#[derive(Clone, Copy, Debug)]
pub(super) enum NativeEvent {
    Click(u64),
    Resize,
}

pub(super) struct EventBatch {
    pub(super) quit: bool,
    pub(super) tick: bool,
    pub(super) events: Vec<NativeEvent>,
}

struct QueueInner {
    events: VecDeque<NativeEvent>,
    tick_pending: bool,
    quit_requested: bool,
    finished: bool,
    content_px: Option<(i32, i32)>,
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
        self.wake.notify_all();
    }

    pub(super) fn mark_finished(&self) {
        let mut inner = self.lock();
        inner.finished = true;
        self.wake.notify_all();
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
    pub(super) shared: Arc<SharedState>,
    pub(super) session: u64,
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

    pub(super) fn destroy_view(&self, handle: u64) -> Result<(), String> {
        self.jni_call(|env, ui| {
            env.call_method(ui, "destroyView", "(J)V", &[JValue::Long(handle as jlong)])?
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

    pub(super) fn set_window_title(&self, title: &str) -> Result<(), String> {
        self.jni_call(|env, ui| {
            let value = env.new_string(title)?;
            let arg: JValue = (&value).into();
            env.call_method(ui, "setWindowTitle", "(Ljava/lang/String;)V", &[arg])?
                .v()
        })
    }

    pub(super) fn measure_view_px(&self, handle: u64, what: i32) -> Result<(i32, i32), String> {
        let packed = self.jni_call(|env, ui| {
            env.call_method(
                ui,
                "measureViewPx",
                "(JI)J",
                &[JValue::Long(handle as jlong), JValue::Int(what as jint)],
            )?
            .j()
        })?;
        Ok(unpack_size(packed))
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
        shared: Arc::new(SharedState::new(content_px)),
        session,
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
        "bridge initialized session={session} density={density} content={content_px:?}"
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
