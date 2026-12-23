//! Minimal JNI entry points for the rsfusion Android example cdylib.
//!
//! `scripts/android-build.sh` selects an example with
//! `RSFUSION_ANDROID_EXAMPLE=<name>`; `build.rs` generates a complete module
//! wrapper containing the selected example's source (so inner doc comments and
//! inner attributes keep working) and publishes it as a generated include.
//! `views/` and `icons/` are symlinked to the repository root so
//! `#[view(path = "...")]` works as-is.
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

use jni::objects::{JClass, JObject};
use jni::sys::{jint, jlong};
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
                    example::run_example();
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
