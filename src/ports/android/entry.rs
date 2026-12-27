//! Generic JNI exports and application entry for ordinary Android binaries.
//!
//! An unmodified Rust binary linked into a shared object (`-C link-arg=-shared`)
//! exposes the generated C `main` symbol. This module provides HostActivity's
//! native callbacks, spawns the Rust core thread, prepares app-private runtime
//! directories/environment, and invokes that application `main` from the core
//! thread with panic guards and session lifecycle handling.

use super::android_api as api;
use super::jni_support::*;
use super::{bridge, support};
use crate::panic_guard::catch_handler;
use jni::objects::{JClass, JObject, JString};
use jni::sys::{jdouble, jint, jlong};
use jni::JNIEnv;
use std::ffi::CString;
use std::os::raw::{c_char, c_int};
use std::path::{Path, PathBuf};

unsafe extern "C" {
    fn main(argc: c_int, argv: *mut *mut c_char) -> c_int;
}

fn report_error(context: &str, message: String) {
    support::log_error(&format!("{context}: {message}"));
}

fn finish_host(env: &mut JNIEnv, ui: &JObject<'_>) {
    let _ = env.call_method(ui, "finishHost", "()V", &[]);
    let _ = env.exception_clear();
}

struct PendingSession {
    session: u64,
    armed: bool,
}

impl PendingSession {
    fn new(session: u64) -> Self {
        Self { session, armed: true }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for PendingSession {
    fn drop(&mut self) {
        if self.armed {
            bridge::finish_session(self.session);
        }
    }
}

fn prepare_app_environment(env: &mut JNIEnv, ui: &JObject<'_>) -> Result<(), String> {
    let files_obj = api::j_obj!(env, ui, "dev/rsfusion/android/host/AndroidHost",
        "getFilesDirPath", "()Ljava/lang/String;", &[])?;
    let cache_obj = api::j_obj!(env, ui, "dev/rsfusion/android/host/AndroidHost",
        "getCacheDirPath", "()Ljava/lang/String;", &[])?;
    let files = to_string(env, &files_obj).ok_or_else(|| "files dir path unavailable".to_string())?;
    let cache = to_string(env, &cache_obj).ok_or_else(|| "cache dir path unavailable".to_string())?;
    if files.is_empty() || cache.is_empty() {
        return Err("files/cache dir path is empty".to_string());
    }
    if files.contains('\0') || cache.contains('\0') {
        return Err("files/cache dir path contains NUL".to_string());
    }
    let files = PathBuf::from(files);
    let cache = PathBuf::from(cache);
    let config = files.join("config");
    let data = files.join("data");
    let tmp = cache.join("tmp");
    for dir in [&files, &cache, &config, &data, &tmp] {
        std::fs::create_dir_all(dir).map_err(|err| format!("create {}: {err}", dir.display()))?;
    }
    std::env::set_var("HOME", &files);
    std::env::set_var("XDG_CONFIG_HOME", &config);
    std::env::set_var("XDG_DATA_HOME", &data);
    std::env::set_var("XDG_CACHE_HOME", &cache);
    std::env::set_var("TMPDIR", &tmp);
    std::env::set_current_dir(Path::new(&files))
        .map_err(|err| format!("chdir {}: {err}", files.display()))?;
    Ok(())
}

fn run_application_main() -> Result<(), String> {
    let program = CString::new("rsfusion-app").map_err(|err| format!("invalid argv: {err}"))?;
    let mut argv = [program.as_ptr() as *mut c_char, std::ptr::null_mut()];
    // SAFETY: the application binary's generated C `main` uses the standard
    // `int main(int, char**)` ABI, and argv remains valid until it returns.
    let status = unsafe { main(1, argv.as_mut_ptr()) };
    if status == 0 {
        Ok(())
    } else {
        Err(format!("application main exited with status {status}"))
    }
}

#[no_mangle]
pub extern "system" fn Java_dev_rsfusion_android_host_HostActivity_nativeStart(
    mut env: JNIEnv<'_>, _class: JClass<'_>, ui: JObject<'_>,
) {
    let result = catch_handler(|| {
        let session = match bridge::init(&mut env, &ui) {
            Ok(session) => session,
            Err(err) => {
                report_error("nativeStart init failed", err);
                finish_host(&mut env, &ui);
                return;
            }
        };
        let mut pending = PendingSession::new(session);
        let setup = catch_handler(|| prepare_app_environment(&mut env, &ui));
        let setup = match setup {
            Ok(Ok(())) => Ok(()),
            Ok(Err(err)) => Err(format!("app environment: {err}")),
            Err(err) => Err(format!("app environment setup panicked: {err}")),
        };
        if let Err(err) = setup {
            report_error("nativeStart setup failed", err);
            finish_host(&mut env, &ui);
            return;
        }
        let spawn = std::thread::Builder::new().name("rsfusion-core".to_string()).spawn(move || {
            bridge::set_core_session(session);
            let result = catch_handler(run_application_main).and_then(|result| result);
            if let Err(err) = result {
                report_error("core thread panic", err);
            }
            bridge::finish_session(session);
        });
        match spawn {
            Ok(_) => pending.disarm(),
            Err(err) => {
                report_error("nativeStart spawn failed", format!("could not spawn core thread: {err}"));
                finish_host(&mut env, &ui);
            }
        }
    });
    if let Err(err) = result {
        report_error("nativeStart panic", err);
    }
}

#[no_mangle]
pub extern "system" fn Java_dev_rsfusion_android_host_HostActivity_nativeOnEvent(
    mut env: JNIEnv<'_>, _class: JClass<'_>, session: jlong, id: jlong, kind: jint, int_arg: jint,
    long_arg: jlong, double_arg: jdouble, text: JString<'_>,
) {
    let result = catch_handler(|| {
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
        bridge::handle_event_with_env(&mut env, session as u64, id as u64, kind, int_arg, long_arg, double_arg,
            payload);
    });
    if let Err(err) = result {
        report_error("nativeOnEvent panic", err);
    }
}

#[no_mangle]
pub extern "system" fn Java_dev_rsfusion_android_host_HostActivity_nativeOnContentResized(
    _env: JNIEnv<'_>, _class: JClass<'_>, session: jlong, width: jint, height: jint,
) {
    let _ = catch_handler(|| {
        bridge::handle_content_resized(session as u64, width, height);
    });
}

#[no_mangle]
pub extern "system" fn Java_dev_rsfusion_android_host_HostActivity_nativeRequestStop(
    _env: JNIEnv<'_>, _class: JClass<'_>, session: jlong,
) {
    let _ = catch_handler(|| {
        bridge::request_quit_from_java(session as u64);
    });
}
