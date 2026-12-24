//! Minimal JNI entry points for the rsfusion Android example cdylib.
//!
//! `scripts/android-build.sh` selects an example with
//! `RSFUSION_ANDROID_EXAMPLE=<name>`; `build.rs` generates a crate-root wrapper
//! containing the selected example's source (rewriting leading inner doc
//! comments so `include!` works, and keeping custom `crate::Type` widgets at
//! crate root) and publishes it as a generated include. `views/` and `icons/`
//! are symlinked to the repository root so `#[view(path = "...")]` works as-is.
//!
//! Threading/JNI rules for the exports:
//! - `nativeStart` is called by `HostActivity` on the Java UI thread. It
//!   initializes the JNI bridge for a fresh session and spawns the Rust core
//!   thread, which runs the example's `main()` (and therefore
//!   `rsfusion::runner::run`) off the Java UI thread.
//! - Java listener/layout callbacks land in the other exports. They carry the
//!   host session id and forward to that session's shared event queue without
//!   blocking the UI thread; stale-session callbacks are ignored.
//! - Every export guards its body with `panic_guard` so a Rust panic can never
//!   unwind across the JNI boundary.

use jni::objects::{JClass, JObject, JString};
use jni::sys::{jdouble, jint, jlong};
use jni::JNIEnv;

include!(env!("RSFUSION_ANDROID_EXAMPLE_WRAPPER"));

fn report_error(context: &str, message: String) {
    rsfusion::ports::android::log_error(&format!("{context}: {message}"));
}

#[no_mangle]
pub extern "system" fn Java_dev_rsfusion_android_host_HostActivity_nativeStart(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    ui: JObject<'_>,
) {
    let result = rsfusion::panic_guard::catch_handler(|| {
        let session = match rsfusion::ports::android::init_bridge(&mut env, &ui) {
            Ok(session) => session,
            Err(err) => {
                report_error("nativeStart init failed", err);
                return;
            }
        };
        let spawn = std::thread::Builder::new()
            .name("rsfusion-core".to_string())
            .spawn(move || {
                rsfusion::ports::android::enter_core_session(session);
                let result = rsfusion::panic_guard::catch_handler(|| {
                    __rsfusion_run_example();
                });
                if let Err(err) = result {
                    report_error("core thread panic", err);
                }
                rsfusion::ports::android::session_finished(session);
            });
        if let Err(err) = spawn {
            report_error(
                "nativeStart spawn failed",
                format!("could not spawn core thread: {err}"),
            );
            rsfusion::ports::android::session_finished(session);
        }
    });
    if let Err(err) = result {
        report_error("nativeStart panic", err);
    }
}

#[no_mangle]
pub extern "system" fn Java_dev_rsfusion_android_host_HostActivity_nativeOnClick(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    session: jlong,
    id: jlong,
) {
    let _ = rsfusion::panic_guard::catch_handler(|| {
        rsfusion::ports::android::handle_click(session as u64, id as u64);
    });
}

#[no_mangle]
pub extern "system" fn Java_dev_rsfusion_android_host_HostActivity_nativeOnEvent(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    session: jlong,
    id: jlong,
    kind: jint,
    int_arg: jint,
    long_arg: jlong,
    double_arg: jdouble,
    text: JString<'_>,
) {
    let result = rsfusion::panic_guard::catch_handler(|| {
        let payload = if text.is_null() {
            None
        } else {
            match env.get_string(&text) {
                Ok(value) => Some(String::from(value)),
                Err(_) => {
                    let _ = env.exception_clear();
                    return;
                }
            }
        };
        rsfusion::ports::android::handle_event(
            session as u64,
            id as u64,
            kind,
            int_arg,
            long_arg,
            double_arg,
            payload,
        );
    });
    if let Err(err) = result {
        report_error("nativeOnEvent panic", err);
    }
}

#[no_mangle]
pub extern "system" fn Java_dev_rsfusion_android_host_HostActivity_nativeOnDialogResult(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    session: jlong,
    request_id: jlong,
    code: jint,
    int_arg: jint,
    long_arg: jlong,
    double_arg: jdouble,
    text: JString<'_>,
) {
    let result = rsfusion::panic_guard::catch_handler(|| {
        let payload = if text.is_null() {
            None
        } else {
            match env.get_string(&text) {
                Ok(value) => Some(String::from(value)),
                Err(_) => {
                    let _ = env.exception_clear();
                    return;
                }
            }
        };
        rsfusion::ports::android::handle_dialog_result(
            session as u64,
            request_id as u64,
            code,
            int_arg,
            long_arg,
            double_arg,
            payload,
        );
    });
    if let Err(err) = result {
        report_error("nativeOnDialogResult panic", err);
    }
}

#[no_mangle]
pub extern "system" fn Java_dev_rsfusion_android_host_HostActivity_nativeOnProgressCancelled(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    session: jlong,
    progress_id: jlong,
) {
    let _ = rsfusion::panic_guard::catch_handler(|| {
        rsfusion::ports::android::handle_progress_cancelled(
            session as u64,
            progress_id as u64,
        );
    });
}

#[no_mangle]
pub extern "system" fn Java_dev_rsfusion_android_host_HostActivity_nativeOnContentResized(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    session: jlong,
    width: jint,
    height: jint,
) {
    let _ = rsfusion::panic_guard::catch_handler(|| {
        rsfusion::ports::android::handle_content_resized(session as u64, width, height);
    });
}

#[no_mangle]
pub extern "system" fn Java_dev_rsfusion_android_host_HostActivity_nativeRequestStop(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    session: jlong,
) {
    let _ = rsfusion::panic_guard::catch_handler(|| {
        rsfusion::ports::android::request_quit(session as u64);
    });
}
