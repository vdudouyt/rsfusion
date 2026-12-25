//! Native Android services dialogs, context menus, progress overlays and file
//! pickers. Orchestration runs on the Rust core thread; UI construction and
//! callbacks live in `dialogs_ui` and Rust UI tasks.

use super::android_api as api;
use super::bridge::{DialogResponse, HostRuntime};
use super::dialogs_ui;
use super::jni_support::*;
use super::runtime::FileRequestUi;
use super::{support::{self, guard_if, guard_some, guard_some_ret, if_some, when}, AndroidBackend};
use crate::menu::MenuItem;
use crate::ports::MsgBoxKind;
use crate::types::{Color, Font};
use jni::objects::{GlobalRef, JObject, JValue};
use jni::JNIEnv;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::Arc;

fn log_skip(message: &str) { support::log_info(&format!("rsfusion: snapshot: {message}")); }

fn start_request(backend: &mut AndroidBackend) -> Option<(Arc<HostRuntime>, u64)> {
    guard_if!(!backend.can_show_services_dialog(), None);
    let host = backend.host.clone()?;
    let request_id = backend.next_dialog_request_id();
    guard_if!(!backend.shared.begin_dialog_request(request_id), None);
    Some((host, request_id))
}

fn cancel_request(backend: &AndroidBackend, request_id: u64) { backend.shared.cancel_dialog_request(request_id); }

fn wait_response(backend: &AndroidBackend, request_id: u64) -> Option<DialogResponse> {
    backend.shared.wait_dialog_response(request_id)
}

fn run_services_dialog<R>(backend: &mut AndroidBackend, skip_message: &str, default: R, error_label: &str,
    show: impl FnOnce(&HostRuntime, u64) -> Result<(), String>, finish: impl FnOnce(DialogResponse) -> R) -> R {
    if backend.snapshot_mode() {
        log_skip(skip_message);
        return default;
    }
    guard_some_ret!((host, request_id) = start_request(backend), default);
    if let Err(err) = show(&host, request_id) {
        support::log_error(&format!("{error_label} dialog failed: {err}"));
        cancel_request(backend, request_id);
        return default;
    }
    match wait_response(backend, request_id) { Some(response) => finish(response), None => default, }
}

pub(super) fn msgbox(backend: &mut AndroidBackend, kind: MsgBoxKind, title: &str, msg: &str) {
    if backend.snapshot_mode() {
        let line = format!("rsfusion: snapshot: msgbox {title}: {msg}");
        match kind {
            MsgBoxKind::Info => support::log_info(&line), MsgBoxKind::Warning => support::log_warn(&line),
            MsgBoxKind::Error => support::log_error(&line),
        }
        return;
    }
    guard_some!((host, request_id) = start_request(backend));
    let kind_code = match kind { MsgBoxKind::Info => 0, MsgBoxKind::Warning => 1, MsgBoxKind::Error => 2, };
    if let Err(err) = dialogs_ui::show_msgbox(&host, request_id, kind_code, title, msg) {
        support::log_error(&format!("msgbox dialog failed: {err}"));
        cancel_request(backend, request_id);
        return;
    }
    let _ = wait_response(backend, request_id);
}

pub(super) fn confirm(backend: &mut AndroidBackend, title: &str, msg: &str) -> bool {
    if backend.snapshot_mode() {
        log_skip(&format!("confirm {title}: {msg}"));
        return false;
    }
    run_services_dialog(backend, "confirm", false, "confirm",
        |host, request_id| dialogs_ui::show_confirm(host, request_id, title, msg), |response| response.code != 0)
}

// ---- File / directory pickers ---------------------------------------------

fn parse_extensions(filter: &str) -> Vec<String> {
    let mut extensions: Vec<String> = Vec::new();
    for raw in filter.split(|c: char| c == ';' || c.is_whitespace()) {
        let token = raw.trim_matches(|c: char| matches!(c, '(' | ')' | '"' | ',' | '\'')).trim();
        guard_some_ret!(ext = token.strip_prefix("*."), continue);
        guard_if!(ext.is_empty() || !ext.chars().all(|c| c.is_ascii_alphanumeric()), continue);
        when!(!extensions.iter().any(|known| known == ext), extensions.push(ext.to_string()););
    }
    extensions
}

fn mime_for_extension(ext: &str) -> Option<&'static str> {
    match ext.to_ascii_lowercase().as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "heic" | "tif" | "tiff" => Some("image/*"),
        "txt" | "md" | "markdown" | "csv" | "log" | "xml" | "html" | "htm" | "css" | "js"
        | "ts" | "rs" | "c" | "h" | "cpp" | "hpp" => Some("text/*"), "pdf" => Some("application/pdf"),
        "json" => Some("application/json"), _ => Option::None,
    }
}

fn sanitize_name(name: &str) -> String {
    guard_if!(name.is_empty(), "file".to_string());
    let cleaned: String = name.chars().map(|c| if c == '/' || c == '\\' || c == '\0' { '_' } else { c }).collect();
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." { "file".to_string() } else { cleaned }
}

fn with_counter(name: &str, counter: usize) -> String {
    guard_if!(counter == 0, name.to_string());
    let slash = name.rfind('/');
    let base = slash.map(|i| &name[i + 1..]).unwrap_or(name);
    match base.rfind('.') {
        Some(dot) if dot > 0 => format!("{}-{}{}", &base[..dot], counter, &base[dot..]),
        _ => format!("{base}-{counter}"),
    }
}

fn reserve_unique_file(dir: &std::path::Path, name: &str) -> Option<PathBuf> {
    let clean = sanitize_name(name);
    for counter in 0..10000usize {
        let candidate = dir.join(if counter == 0 { clean.clone() } else { with_counter(&clean, counter) });
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&candidate)
        {
            Ok(_) => return Some(candidate), Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return Option::None,
        }
    }
    Option::None
}

fn delete_recursively(target: &std::path::Path) {
    if target.is_dir() {
        if let Ok(entries) = std::fs::read_dir(target) {
            entries.flatten().into_iter().for_each(|entry| { delete_recursively(&entry.path()); });
        }
        let _ = std::fs::remove_dir(target);
    } else if target.exists() {
        let _ = std::fs::remove_file(target);
    }
}

fn unique_token() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    format!("{nanos:x}-{:x}", NEXT.fetch_add(1, Ordering::SeqCst))
}


fn send_response(shared: &Arc<super::bridge::SharedState>, request_id: u64, code: i32, text: Option<String>) -> bool {
    shared.complete_dialog_request(request_id, DialogResponse {
            code, int_arg: 0, long_arg: 0, double_arg: 0.0, text,
        })
}

fn start_file_request(backend: &mut AndroidBackend, request_id: u64, kind: i32, filter: &str) -> Result<(), String> {
    guard_some_ret!(host = backend.host.clone(), Err("no host".to_string()));
    let filter = filter.to_string();
    static NEXT_REQUEST_CODE: AtomicI32 = AtomicI32::new(4200);
    let request_code = {
        let mut code = NEXT_REQUEST_CODE.fetch_add(1, Ordering::SeqCst);
        if code > 65000 || code < 4200 {
            code = 4200;
            NEXT_REQUEST_CODE.store(4201, Ordering::SeqCst);
        }
        code
    };
    // Store pending request before launching so an immediate result is found.
    support::lock_or_recover!(host.ui_state.file_requests).insert(request_code, FileRequestUi {
                kind, request_id,
            });
    let result = host.call_ui(move |env, host| {
        let intent = if kind == 0 {
                        let action_obj: JObject = jobj_string(env, "android.intent.action.OPEN_DOCUMENT")?;
            let intent = jnew!(env, "android/content/Intent", "(Ljava/lang/String;)V", &[JValue::Object(&action_obj)])?;
                        let category_obj: JObject = jobj_string(env, "android.intent.category.OPENABLE")?;
            let _ = api::j_ignore!(env, &intent, "android/content/Intent", "addCategory", "(Ljava/lang/String;)Landroid/content/Intent;",
                &[JValue::Object(&category_obj)]);
            let _ = api::j_ignore!(env, &intent, "android/content/Intent", "addFlags", "(I)Landroid/content/Intent;",
                &[JValue::Int(1)]);
                        let mime_all_obj: JObject = jobj_string(env, "*/*")?;
            let _ = api::j_ignore!(env, &intent, "android/content/Intent", "setType", "(Ljava/lang/String;)Landroid/content/Intent;",
                &[JValue::Object(&mime_all_obj)]);
            let extensions = parse_extensions(&filter);
            let mut mimes: Vec<String> = Vec::new();
            let mut all_known = !extensions.is_empty();
            for ext in &extensions {
                match mime_for_extension(ext) {
                    Some(mime) => {
                        when!(!mimes.iter().any(|m| m == mime), mimes.push(mime.to_string()););
                    }
                    Option::None => {
                        all_known = false;
                        break;
                    }
                }
            }
            if all_known && !mimes.is_empty() {
                let array = string_array(env, &mimes)?;
                                let extra_obj: JObject = jobj_string(env, "android.intent.extra.MIME_TYPES")?;
                let _ = api::j_ignore!(env, &intent, "android/content/Intent", "putExtra", "(Ljava/lang/String;[Ljava/lang/String;)Landroid/content/Intent;",
                    &[JValue::Object(&extra_obj), JValue::Object(&array)]);
            }
            intent
        } else {
                        let action_obj: JObject = jobj_string(env, "android.intent.action.OPEN_DOCUMENT_TREE")?;
            let intent = jnew!(env, "android/content/Intent", "(Ljava/lang/String;)V", &[JValue::Object(&action_obj)])?;
            let _ = api::j_ignore!(env, &intent, "android/content/Intent", "addFlags", "(I)Landroid/content/Intent;",
                &[JValue::Int(1)]);
            intent
        };
        api::j_void!(env, host.activity.as_obj(), "android/app/Activity", "startActivityForResult", "(Landroid/content/Intent;I)V",
            &[JValue::Object(&intent), JValue::Int(request_code)])
    });
    if let Err(err) = result {
        support::lock_or_recover!(host.ui_state.file_requests).remove(&request_code);
        return Err(err);
    }
    Ok(())
}

fn pick_document(backend: &mut AndroidBackend, title: &str, kind: i32, filter: &str, skip_message: &str,
    error_label: &str) -> Option<PathBuf> {
    if backend.snapshot_mode() {
        log_skip(skip_message);
        return Option::None;
    }
    let (_host, request_id) = start_request(backend)?;
    if let Err(err) = start_file_request(backend, request_id, kind, filter) {
        support::log_error(&format!("{error_label} dialog failed: {err}"));
        cancel_request(backend, request_id);
        return Option::None;
    }
    let _ = title;
    let response = wait_response(backend, request_id)?;
    guard_if!(response.code == 0, Option::None);
    response.text.filter(|path| !path.is_empty()).map(PathBuf::from)
}

pub(super) fn open_file(backend: &mut AndroidBackend, title: &str, filter: &str) -> Option<PathBuf> {
    pick_document(backend, title, 0, filter, "open file dialog skipped", "open file")
}

pub(super) fn pick_directory(backend: &mut AndroidBackend, title: &str) -> Option<PathBuf> {
    pick_document(backend, title, 1, "", "directory dialog skipped", "directory")
}

struct AndroidDirs {
    external_documents: Option<PathBuf>, external_root: Option<PathBuf>, internal_files: Option<PathBuf>,
}

fn android_dirs(host: &HostRuntime) -> Option<AndroidDirs> {
    host.call_ui(|env, host| {
        let file_path = |env: &mut JNIEnv, file: JObject<'_>| -> Option<PathBuf> {
            let path = api::j_obj!(env, &file, "java/io/File", "getAbsolutePath", "()Ljava/lang/String;", &[]).ok()?;
            to_string(env, &path).map(PathBuf::from)
        };
        let get_dir = |env: &mut JNIEnv, call: &'static str, arg: Option<&str>| -> Option<PathBuf> {
            let obj = match arg { Some(arg) => jobj_string(env, arg).ok()?, None => JObject::null(), };
            let file = api::j_obj!(env, host.activity.as_obj(), "android/content/Context", call,
                "(Ljava/lang/String;)Ljava/io/File;", &[JValue::Object(&obj)]).ok()?;
            file_path(env, file)
        };
        let external_documents = get_dir(env, "getExternalFilesDir", Some("Documents"));
        let external_root = get_dir(env, "getExternalFilesDir", None);
        let internal_files = api::j_obj!(env, host.activity.as_obj(), "android/content/Context",
            "getFilesDir", "()Ljava/io/File;", &[]).ok().and_then(|file| file_path(env, file));
        Ok(AndroidDirs { external_documents, external_root, internal_files })
    }).ok()
}

pub(super) fn save_file(backend: &mut AndroidBackend, title: &str, filter: &str) -> Option<PathBuf> {
    if backend.snapshot_mode() {
        log_skip("save file dialog skipped");
        return Option::None;
    }
    guard_if!(!backend.can_show_services_dialog(), Option::None);
    let host = backend.host.clone()?;
    let dirs = android_dirs(&host)?;
    let extensions = parse_extensions(filter);
    let cleaned: String = title.chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, ' ' | '_' | '.' | '-') { c } else { '_' }).collect();
    let cleaned = cleaned.trim().trim_start_matches('.').to_string();
    let stem = if cleaned.is_empty() { "Untitled".to_string() } else { cleaned };
    let filename = if extensions.is_empty() {
        stem
    } else {
        format!("{stem}.{}", extensions[0])
    };
    let clean = sanitize_name(&filename);
    let candidates = [dirs.external_documents, dirs.external_root, dirs.internal_files];
    for directory in candidates.into_iter().flatten() {
        guard_if!(std::fs::create_dir_all(&directory).is_err(), continue);
        guard_if!(!directory.is_dir(), continue);
        if let Some(candidate) = reserve_unique_file(&directory, &clean) {
            return Some(candidate);
        }
    }
    Option::None
}

// ---- Context menu / colour / font / input --------------------------------

pub(super) fn show_context_menu(backend: &mut AndroidBackend, items: &[MenuItem]) -> Option<usize> {
    let mut labels = Vec::new();
    let mut enabled = Vec::new();
    let mut original_indices = Vec::new();
    for (index, item) in items.iter().enumerate() {
        guard_if!(item.separator, continue);
        let has_action = item.action.as_deref().is_some_and(|name| !name.is_empty());
        let is_submenu = !item.children.is_empty();
        guard_if!(item.label.is_empty() && !has_action && !is_submenu && item.checked.is_none(), continue);
        let mut label = item.label.clone();
        when!(item.checked == Some(true), label = format!("✓ {label}"););
        when!(is_submenu && !label.is_empty(), label.push_str(" ›"););
        labels.push(label);
        enabled.push(has_action && !is_submenu);
        original_indices.push(index.min(i32::MAX as usize) as i32);
    }
    guard_if!(labels.is_empty(), Option::None);
    run_services_dialog(backend, "context menu skipped", Option::None, "context menu", |host, request_id| {
            dialogs_ui::show_context_menu(host, request_id, &labels, &enabled, &original_indices)
        }, |response| {
            guard_if!(response.code == 0 || response.int_arg < 0, Option::None);
            let selected = response.int_arg as usize;
            (selected < items.len()).then_some(selected)
        })
}

fn color_to_wire(color: Color) -> (i32, i32) {
    match color {
        Color::Inherit => (0, 0), Color::Black => (1, 0), Color::White => (2, 0), Color::Red => (3, 0),
        Color::Green => (4, 0), Color::Blue => (5, 0), Color::Custom(r, g, b) => {
            let rgb = ((r as i32) << 16) | ((g as i32) << 8) | b as i32;
            (6, rgb)
        }
    }
}

fn color_from_wire(kind: i32, rgb: i64) -> Option<Color> {
    match kind {
        0 => Some(Color::Inherit), 1 => Some(Color::Black), 2 => Some(Color::White), 3 => Some(Color::Red),
        4 => Some(Color::Green), 5 => Some(Color::Blue), 6 => {
            let bits = rgb.max(0) as u32;
            Some(Color::Custom(((bits >> 16) & 0xff) as u8, ((bits >> 8) & 0xff) as u8, (bits & 0xff) as u8))
        }
        _ => Option::None,
    }
}

pub(super) fn color_dialog(backend: &mut AndroidBackend, initial: Color) -> Option<Color> {
    let (initial_kind, initial_rgb) = color_to_wire(initial);
    run_services_dialog(backend, "colour dialog skipped", Option::None, "colour",
        |host, request_id| dialogs_ui::show_color(host, request_id, initial_kind, initial_rgb),
        |response| (response.code != 0).then(|| color_from_wire(response.int_arg, response.long_arg)).flatten())
}

pub(super) fn font_dialog(backend: &mut AndroidBackend, initial: Font) -> Option<Font> {
    let family = initial.family.clone();
    run_services_dialog(backend, "font dialog skipped", Option::None, "font", |host, request_id| dialogs_ui::show_font(
            host, request_id,&initial.family, initial.point_size, initial.bold, initial.italic, initial.underline,
            initial.strikeout), move |response| {
            guard_if!(response.code == 0, Option::None);
            let flags = response.int_arg;
            let point_size = response.long_arg;
            let family = response.text.filter(|family| !family.is_empty()).unwrap_or_else(|| family.clone());
            Some(Font {
                family,
                point_size: if (1..=512).contains(&point_size) { point_size as i32 } else { initial.point_size },
                bold: flags & 1 != 0, italic: flags & 2 != 0, underline: flags & 4 != 0, strikeout: flags & 8 != 0,
            })
        })
}

pub(super) fn input_text(backend: &mut AndroidBackend, title: &str, label: &str, initial: &str, password: bool,
) -> Option<String> {
    run_services_dialog(backend, "text input skipped", Option::None, "input_text", |host, request_id| {
            dialogs_ui::show_input_text(host, request_id, title, label, initial, password)
        }, |response| (response.code != 0).then_some(response.text.unwrap_or_default()))
}

pub(super) fn input_int(backend: &mut AndroidBackend, title: &str, label: &str, initial: i64, min: i64, max: i64,
    step: i64) -> Option<i64> {
    let _ = step;
    run_services_dialog(backend, "integer input skipped", Option::None, "input_int", |host, request_id| {
            dialogs_ui::show_input_int(host, request_id, title, label, initial, min, max)
        }, |response| {
            guard_if!(response.code == 0, Option::None);
            let value = if min <= max { response.long_arg.clamp(min, max) } else { response.long_arg };
            Some(value)
        })
}

pub(super) fn input_double(backend: &mut AndroidBackend, title: &str, label: &str, initial: f64, min: f64, max: f64,
    decimals: i32) -> Option<f64> {
    run_services_dialog(backend, "number input skipped", Option::None, "input_double", |host, request_id| {
            dialogs_ui::show_input_double(host, request_id, title, label, initial, min, max, decimals)
        }, |response| {
            guard_if!(response.code == 0, Option::None);
            let mut value = response.double_arg;
            when!(!value.is_finite(), value = initial;);
            when!(min.is_finite() && max.is_finite() && min <= max, value = value.clamp(min, max););
            Some(value)
        })
}

pub(super) fn input_item(backend: &mut AndroidBackend, title: &str, label: &str, items: &[String], current: usize,
    editable: bool) -> Option<usize> {
    if backend.snapshot_mode() {
        log_skip("item input skipped");
        return Option::None;
    }
    guard_if!(items.is_empty(), Option::None);
    let current = current.min(i32::MAX as usize) as i32;
    run_services_dialog(backend, "item input skipped", Option::None, "input_item", |host, request_id| {
            dialogs_ui::show_input_item(host, request_id, title, label, items, current, editable)
        }, |response| {
            guard_if!(response.code == 0 || response.int_arg < 0, Option::None);
            let index = response.int_arg as usize;
            (index < items.len()).then_some(index)
        })
}

// ---- Progress dialogs ------------------------------------------------------

pub(super) fn progress_open(backend: &mut AndroidBackend, title: &str, label: &str, min: i64, max: i64,
    cancelable: bool) -> u64 {
    if backend.snapshot_mode() {
        log_skip("progress dialog skipped");
        return 0;
    }
    guard_if!(!backend.can_show_services_dialog(), 0);
    guard_some!(host = backend.host.clone());
    let id = backend.next_progress_dialog_id();
    guard_if!(!backend.shared.register_progress(id), 0);
    dialogs_ui::cancel_pending_progress(&host, id);
    let opened = dialogs_ui::open_progress(&host, id, title, label, min, max, cancelable);
    if matches!(opened, Ok(true)) {
        return id;
    }
    let _ = dialogs_ui::close_progress(&host, id);
    let _ = backend.shared.close_progress(id);
    match opened {
        Err(err) => support::log_error(&format!("progress dialog open failed: {err}")),
        _ => support::log_warn("progress dialog did not show"),
    }
    0
}

pub(super) fn progress_set_value(backend: &mut AndroidBackend, id: u64, value: i64, label: &str) {
    guard_if!(backend.snapshot_mode() || id == 0);
    if_some!(host = backend.host.as_ref(), dialogs_ui::set_progress_value(host, id, value, label););
}

pub(super) fn progress_cancelled(backend: &AndroidBackend, id: u64) -> bool {
    guard_if!(backend.snapshot_mode() || id == 0, false);
    backend.shared.progress_is_cancelled(id)
}

pub(super) fn progress_close(backend: &mut AndroidBackend, id: u64) -> bool {
    guard_if!(backend.snapshot_mode() || id == 0, false);
    let java_cancelled = match backend.host.as_ref().map(|host| dialogs_ui::close_progress(host, id)) {
        Some(Ok(value)) => value, Some(Err(err)) => {
            support::log_warn(&format!("closeProgressDialog failed: {err}"));
            false
        }
        None => false,
    };
    backend.shared.close_progress(id) || java_cancelled
}

// ---- Teardown / activity results ------------------------------------------

pub(super) fn handle_destroy(host: &HostRuntime) {
    dialogs_ui::teardown_progress(host);
    let requests: Vec<FileRequestUi> = {
        let mut requests = support::lock_or_recover!(host.ui_state.file_requests);
        requests.drain().map(|(_, request)| request).collect()
    };
    requests.into_iter().for_each(|request| { send_response(&host.shared, request.request_id, 0, Option::None); });
    let copies: Vec<(u64, Arc<AtomicBool>)> = {
        let mut copies = support::lock_or_recover!(host.ui_state.file_copies);
        copies.drain().collect()
    };
    for (request_id, cancel) in copies {
        cancel.store(true, Ordering::SeqCst);
        send_response(&host.shared, request_id, 0, Option::None);
    }
}

pub(super) fn handle_activity_result(host: &Arc<HostRuntime>, request_code: i32, result_code: i32, uri: Option<String>,
) {
    let request = support::lock_or_recover!(host.ui_state.file_requests).remove(&request_code);
    guard_some!(request = request);
    let Some(uri) = uri else {
        send_response(&host.shared, request.request_id, 0, Option::None);
        return;
    };
    if result_code != -1 {
        send_response(&host.shared, request.request_id, 0, Option::None);
        return;
    }
    let cancel = Arc::new(AtomicBool::new(false));
    support::lock_or_recover!(host.ui_state.file_copies).insert(request.request_id, Arc::clone(&cancel));
    let vm = match unsafe { jni::JavaVM::from_raw(host.vm.get_java_vm_pointer()) } {
        Ok(vm) => vm, Err(err) => {
            support::log_error(&format!("dialog copy JavaVM handle failed: {err}"));
            support::lock_or_recover!(host.ui_state.file_copies).remove(&request.request_id);
            send_response(&host.shared, request.request_id, 0, Option::None);
            return;
        }
    };
    let activity = host.activity.clone();
    let shared = Arc::clone(&host.shared);
    let host_for_copy = Arc::clone(host);
    let request_id = request.request_id;
    let kind = request.kind;
    let uri = uri;
    let cancel_for_thread = Arc::clone(&cancel);
    let spawn = std::thread::Builder::new().name("rsfusion-dialog-io".to_string()).spawn(move || {
            let result = match vm.attach_current_thread() {
                Ok(mut env) => {
                    local_frame(&mut env, |env| {
                        copy_document(env, &activity, &uri, kind, &cancel_for_thread)
                    })
                }
                Err(err) => {
                    support::log_warn(&format!("dialog copy attach failed: {err}"));
                    Option::None
                }
            };
            let cancelled = cancel_for_thread.load(Ordering::SeqCst) || !shared_is_active(&shared)
                || host_for_copy.shared.is_quit_requested() || host_for_copy.shared.is_finished();
            if cancelled {
                if_some!(path = result.as_deref(), delete_recursively(std::path::Path::new(path)););
                send_response(&shared, request_id, 0, Option::None);
            } else {
                match result {
                    Some(path) => {
                        when!(!send_response(&shared, request_id, 1, Some(path.clone())),
                            delete_recursively(std::path::Path::new(&path)););
                    }
                    Option::None => {
                        send_response(&shared, request_id, 0, Option::None);
                    }
                }
            }
            support::lock_or_recover!(host_for_copy.ui_state.file_copies).remove(&request_id);
        });
    if spawn.is_err() {
        support::lock_or_recover!(host.ui_state.file_copies).remove(&request.request_id);
        send_response(&host.shared, request.request_id, 0, Option::None);
    }
}

fn shared_is_active(shared: &Arc<super::bridge::SharedState>) -> bool {
    !shared.is_quit_requested() && !shared.is_finished()
}

fn copy_document(env: &mut JNIEnv, activity: &GlobalRef, uri_text: &str, kind: i32, cancel: &Arc<AtomicBool>,
) -> Option<String> {
    let app = api::j_obj!(env, activity.as_obj(), "android/content/ContextWrapper", "getApplicationContext", "()Landroid/content/Context;",
        &[]).ok()?;
    let resolver = api::j_obj!(env, &app, "android/content/Context", "getContentResolver", "()Landroid/content/ContentResolver;",
        &[]).ok()?;
    let cache_file = api::j_obj!(env, &app, "android/content/Context", "getCacheDir", "()Ljava/io/File;", &[]).ok()?;
    let cache_path_obj = api::j_obj!(env, &cache_file, "java/io/File", "getAbsolutePath", "()Ljava/lang/String;", &[])
    .ok()?;
    let cache_path = to_string(env, &cache_path_obj)?;
    let cache_root = PathBuf::from(cache_path);
    let uri_text_obj = jobj_string(env, uri_text).ok()?;
    let uri = jcall_static!(env, "android/net/Uri",
        "parse", "(Ljava/lang/String;)Landroid/net/Uri;", &[JValue::Object(&uri_text_obj)]).ok()
    .and_then(|v| ret_object(v).ok())?;
    let picked = cache_root.join("rsfusion-dialogs/picked");
    std::fs::create_dir_all(&picked).ok()?;
    let staging_base = cache_root.join("rsfusion-dialogs/staging");
    std::fs::create_dir_all(&staging_base).ok()?;
    let staging = staging_base.join(unique_token());
    std::fs::create_dir_all(&staging).ok()?;
    let result = if kind == 0 { copy_open_document(env, &resolver, &uri, &picked, &staging, cancel) } else {
        copy_document_tree(env, &resolver, &uri, &picked, &staging, cancel)
    };
    delete_recursively(&staging);
    result.map(|path| path.to_string_lossy().into_owned())
}

fn open_input_stream<'local>(env: &mut JNIEnv<'local>, resolver: &JObject<'_>, uri: &JObject<'_>,
) -> Option<JObject<'local>> {
    api::j_obj!(env, resolver, "android/content/ContentResolver", "openInputStream", "(Landroid/net/Uri;)Ljava/io/InputStream;",
        &[JValue::Object(uri)]).ok().filter(|stream| !stream.is_null())
}

fn copy_stream(env: &mut JNIEnv, resolver: &JObject<'_>, uri: &JObject<'_>, destination: &std::path::Path,
    cancel: &Arc<AtomicBool>) -> Option<()> {
    let stream = open_input_stream(env, resolver, uri)?;
    let mut output = std::fs::File::create(destination).ok()?;
    let chunk = 65536usize;
    let array = env.new_byte_array(chunk as i32).ok()?;
    let mut buffer: Vec<i8> = vec![0; chunk];
    loop {
        guard_if!(cancel.load(Ordering::SeqCst), Option::None);
        let read = ret_int(jcall!(env, &stream, "java/io/InputStream",
                "read", "([BII)I", &[JValue::Object(&array), JValue::Int(0), JValue::Int(chunk as i32), ]).ok()?).ok()?;
        guard_if!(read < 0, break);
        guard_if!(read == 0, continue);
        env.get_byte_array_region(&array, 0, &mut buffer[..read as usize]).ok()?;
        let bytes: Vec<u8> = buffer[..read as usize].iter().map(|value| *value as u8).collect();
        std::io::Write::write_all(&mut output, &bytes).ok()?;
    }
    std::io::Write::flush(&mut output).ok()?;
    let _ = jcall!(env, &stream, "java/io/InputStream", "close", "()V", &[]);
    Some(())
}

fn close_cursor(env: &mut JNIEnv, cursor: &JObject<'_>) {
    let _ = api::j_void!(env, cursor, "android/database/Cursor", "close", "()V", &[]);
}

fn cursor_column(env: &mut JNIEnv, cursor: &JObject<'_>, name: &str) -> i32 {
    let Ok(value) = jstring(env, name) else { return -1 };
    let obj: JObject = value.into();
    api::j_i32!(env, cursor, "android/database/Cursor", "getColumnIndex", "(Ljava/lang/String;)I",
        &[JValue::Object(&obj)]).unwrap_or(-1)
}

fn query_cursor<'local>(env: &mut JNIEnv<'local>, resolver: &JObject<'_>, uri: &JObject<'_>, projection: &JObject<'_>,
) -> Option<JObject<'local>> {
    api::j_obj!(env, resolver, "android/content/ContentResolver", "query",
        "(Landroid/net/Uri;[Ljava/lang/String;Ljava/lang/String;[Ljava/lang/String;Ljava/lang/String;)Landroid/database/Cursor;",
        &[JValue::Object(uri), JValue::Object(projection), JValue::Object(&JObject::null()),
          JValue::Object(&JObject::null()), JValue::Object(&JObject::null()), ]).ok().filter(|cursor| !cursor.is_null())
}

fn register_tree_document(document_id: &str, visited: &mut HashSet<String>, count: &mut usize) -> bool {
    if !visited.insert(document_id.to_string()) {
        support::log_warn("directory copy cycle or duplicate document id detected");
        return false;
    }
    *count += 1;
    if *count > MAX_TREE_DOCUMENTS {
        support::log_warn("directory copy document limit exceeded");
        return false;
    }
    true
}

fn display_name(env: &mut JNIEnv, resolver: &JObject<'_>, uri: &JObject<'_>) -> String {
    let projection = match string_array(env, &["_display_name".to_string()]) {
        Ok(array) => array, Err(_) => return "file".to_string(),
    };
    if let Some(cursor) = query_cursor(env, resolver, uri, &projection) {
        let mut name = None;
        if api::j_bool!(env, &cursor, "android/database/Cursor", "moveToFirst", "()Z", &[]).unwrap_or(false) {
            let index = cursor_column(env, &cursor, "_display_name");
            if index >= 0 {
                if let Ok(value) = api::j_obj!(env, &cursor, "android/database/Cursor", "getString", "(I)Ljava/lang/String;",
                    &[JValue::Int(index)]) {
                    if let Some(text) = to_string(env, &value) {
                        when!(!text.is_empty(), name = Some(sanitize_name(&text)););
                    }
                }
            }
        }
        close_cursor(env, &cursor);
        guard_if!(let Some(name) = name, name);
    }
    if let Ok(last) = api::j_obj!(env, uri, "android/net/Uri", "getLastPathSegment", "()Ljava/lang/String;", &[]) {
        if_some!(text = to_string(env, &last), guard_if!(!text.is_empty(), sanitize_name(&text)););
    }
    "file".to_string()
}

fn copy_open_document(env: &mut JNIEnv, resolver: &JObject<'_>, uri: &JObject<'_>, picked: &std::path::Path,
    staging: &std::path::Path, cancel: &Arc<AtomicBool>) -> Option<PathBuf> {
    let name = display_name(env, resolver, uri);
    let staged_file = staging.join(&name);
    copy_stream(env, resolver, uri, &staged_file, cancel)?;
    guard_if!(cancel.load(Ordering::SeqCst), Option::None);
    let reserved = reserve_unique_file(picked, &name)?;
    if std::fs::rename(&staged_file, &reserved).is_err() {
        if std::fs::copy(&staged_file, &reserved).is_err() {
            let _ = std::fs::remove_file(&reserved);
            return Option::None;
        }
    }
    Some(reserved)
}

struct TreeChild { document_id: String, name: String, directory: bool, }

const MAX_TREE_DEPTH: usize = 64;
const MAX_TREE_DOCUMENTS: usize = 10000;

fn cursor_string(env: &mut JNIEnv, cursor: &JObject<'_>, index: i32) -> Option<String> {
    guard_if!(index < 0, Option::None);
    local_frame(env, |env| {
        api::j_obj!(env, cursor, "android/database/Cursor", "getString", "(I)Ljava/lang/String;", &[JValue::Int(index)])
        .ok().and_then(|value| to_string(env, &value))
    })
}

fn copy_tree_document(env: &mut JNIEnv, resolver: &JObject<'_>, tree_uri: &JObject<'_>, document_id: &str,
    directory: &std::path::Path, cancel: &Arc<AtomicBool>, visited: &mut HashSet<String>, depth: usize,
    document_count: &mut usize) -> bool {
    guard_if!(depth > MAX_TREE_DEPTH || document_id.is_empty(), false);
    guard_if!(!register_tree_document(document_id, visited, document_count), false);
    let children = match local_frame(env, |env| -> Option<Vec<TreeChild>> {
        let document_value: JObject = jstring(env, document_id).ok()?.into();
        let children_uri = jcall_static!(env, "android/provider/DocumentsContract",
            "buildChildDocumentsUriUsingTree", "(Landroid/net/Uri;Ljava/lang/String;)Landroid/net/Uri;",
            &[JValue::Object(tree_uri), JValue::Object(&document_value)]).and_then(ret_object).ok()?;
        let projection = string_array(env, &["document_id".to_string(), "_display_name".to_string(), "mime_type".to_string()]).ok()?;
        let cursor = query_cursor(env, resolver, &children_uri, &projection)?;
        let id_index = cursor_column(env, &cursor, "document_id");
        let name_index = cursor_column(env, &cursor, "_display_name");
        let mime_index = cursor_column(env, &cursor, "mime_type");
        if id_index < 0 {
            close_cursor(env, &cursor);
            return None;
        }
        let mut children: Vec<TreeChild> = Vec::new();
        loop {
            if cancel.load(Ordering::SeqCst) {
                close_cursor(env, &cursor);
                return None;
            }
            guard_if!(!api::j_bool!(env, &cursor, "android/database/Cursor", "moveToNext", "()Z", &[]).unwrap_or(false), break);
            guard_some_ret!(child_id = cursor_string(env, &cursor, id_index).filter(|id| !id.is_empty()), continue);
            let name = cursor_string(env, &cursor, name_index).unwrap_or_default();
            let mime = cursor_string(env, &cursor, mime_index).unwrap_or_default();
            children.push(TreeChild {
                document_id: child_id, name, directory: mime == "vnd.android.document/directory",
            });
            if *document_count + children.len() > MAX_TREE_DOCUMENTS {
                close_cursor(env, &cursor);
                return None;
            }
        }
        close_cursor(env, &cursor);
        Some(children)
    }) {
        Some(children) => children, None => return false,
    };
    for child in children {
        guard_if!(cancel.load(Ordering::SeqCst), false);
        let safe_name = sanitize_name(if child.name.is_empty() { "item" } else { &child.name });
        if child.directory {
            let mut child_dir = directory.join(&safe_name);
            let mut suffix = 1usize;
            while child_dir.exists() {
                child_dir = directory.join(with_counter(&safe_name, suffix));
                suffix += 1;
            }
            guard_if!(std::fs::create_dir_all(&child_dir).is_err(), false);
            if !copy_tree_document(env, resolver, tree_uri, &child.document_id, &child_dir, cancel, visited, depth + 1,
                document_count) {
                return false;
            }
        } else {
            guard_if!(!register_tree_document(&child.document_id, visited, document_count), false);
            let mut child_file = directory.join(&safe_name);
            let mut suffix = 1usize;
            while child_file.exists() {
                child_file = directory.join(with_counter(&safe_name, suffix));
                suffix += 1;
            }
            let copied = local_frame(env, |env| {
                let child_doc_value: JObject = match jstring(env, &child.document_id) {
                    Ok(s) => s.into(), Err(_) => return false,
                };
                let child_uri = match jcall_static!(env, "android/provider/DocumentsContract",
                    "buildDocumentUriUsingTree", "(Landroid/net/Uri;Ljava/lang/String;)Landroid/net/Uri;", &[JValue::Object(tree_uri), JValue::Object(&child_doc_value)])
                .and_then(ret_object)
                {
                    Ok(uri) => uri, Err(_) => return false,
                };
                copy_stream(env, resolver, &child_uri, &child_file, cancel).is_some()
            });
            guard_if!(!copied, false);
        }
    }
    true
}

fn copy_document_tree(env: &mut JNIEnv, resolver: &JObject<'_>, tree_uri: &JObject<'_>, picked: &std::path::Path,
    staging: &std::path::Path, cancel: &Arc<AtomicBool>) -> Option<PathBuf> {
    let root_id = jcall_static!(env, "android/provider/DocumentsContract",
        "getTreeDocumentId", "(Landroid/net/Uri;)Ljava/lang/String;", &[JValue::Object(tree_uri)]).ok()
    .and_then(|v| ret_object(v).ok()).and_then(|obj| to_string(env, &obj))?;
    guard_if!(root_id.is_empty(), Option::None);
    let staged_root = staging.join("folder");
    std::fs::create_dir_all(&staged_root).ok()?;
    let mut visited = HashSet::new();
    let mut document_count = 0usize;
    if !copy_tree_document(env, resolver, tree_uri, &root_id, &staged_root, cancel, &mut visited, 0,
        &mut document_count) {
        return Option::None;
    }
    guard_if!(cancel.load(Ordering::SeqCst), Option::None);
    for _ in 0..32 {
        let unique = format!("folder-{}", &unique_token().chars().filter(|c| c.is_ascii_alphanumeric()).take(12).collect::<String>());
        let destination = picked.join(unique);
        guard_if!(destination.exists(), continue);
        guard_if!(std::fs::rename(&staged_root, &destination).is_ok(), Some(destination));
        guard_if!(destination.exists(), continue);
        break;
    }
    Option::None
}
