//! Native Android services dialogs, context menus, progress overlays and file
//! pickers. Orchestration runs on the Rust core thread; UI construction and
//! callbacks live in `dialogs_ui` and Rust UI tasks.

use super::android_api as api;
use super::bridge::{DialogResponse, HostRuntime};
use super::dialogs_ui;
use super::jni_support::*;
use super::runtime::FileRequestUi;
use super::{support, AndroidBackend};
use crate::menu::MenuItem;
use crate::ports::MsgBoxKind;
use crate::types::{Color, Font};
use jni::objects::{GlobalRef, JObject, JValue};
use jni::JNIEnv;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::Arc;

fn log_skip(message: &str) {
    support::log_info(&format!("rsfusion: snapshot: {message}"));
}

fn start_request(backend: &mut AndroidBackend) -> Option<(Arc<HostRuntime>, u64)> {
    if !backend.can_show_services_dialog() {
        return None;
    }
    let host = backend.host.clone()?;
    let request_id = backend.next_dialog_request_id();
    if !backend.shared.begin_dialog_request(request_id) {
        return None;
    }
    Some((host, request_id))
}

fn cancel_request(backend: &AndroidBackend, request_id: u64) {
    backend.shared.cancel_dialog_request(request_id);
}

fn wait_response(backend: &AndroidBackend, request_id: u64) -> Option<DialogResponse> {
    backend.shared.wait_dialog_response(request_id)
}

pub(super) fn msgbox(backend: &mut AndroidBackend, kind: MsgBoxKind, title: &str, msg: &str) {
    if backend.snapshot_mode() {
        let line = format!("rsfusion: snapshot: msgbox {title}: {msg}");
        match kind {
            MsgBoxKind::Info => support::log_info(&line),
            MsgBoxKind::Warning => support::log_warn(&line),
            MsgBoxKind::Error => support::log_error(&line),
        }
        return;
    }
    let Some((host, request_id)) = start_request(backend) else {
        return;
    };
    let kind_code = match kind {
        MsgBoxKind::Info => 0,
        MsgBoxKind::Warning => 1,
        MsgBoxKind::Error => 2,
    };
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
    let Some((host, request_id)) = start_request(backend) else {
        return false;
    };
    if let Err(err) = dialogs_ui::show_confirm(&host, request_id, title, msg) {
        support::log_error(&format!("confirm dialog failed: {err}"));
        cancel_request(backend, request_id);
        return false;
    }
    wait_response(backend, request_id).is_some_and(|response| response.code != 0)
}

// ---- File / directory pickers ---------------------------------------------

fn parse_extensions(filter: &str) -> Vec<String> {
    let mut extensions: Vec<String> = Vec::new();
    for raw in filter.split(|c: char| c == ';' || c.is_whitespace()) {
        let token = raw
            .trim_matches(|c: char| matches!(c, '(' | ')' | '"' | ',' | '\''))
            .trim();
        let Some(ext) = token.strip_prefix("*.") else {
            continue;
        };
        if ext.is_empty() || !ext.chars().all(|c| c.is_ascii_alphanumeric()) {
            continue;
        }
        if !extensions.iter().any(|known| known == ext) {
            extensions.push(ext.to_string());
        }
    }
    extensions
}

fn mime_for_extension(ext: &str) -> Option<&'static str> {
    match ext.to_ascii_lowercase().as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "heic" | "tif" | "tiff" => {
            Some("image/*")
        }
        "txt" | "md" | "markdown" | "csv" | "log" | "xml" | "html" | "htm" | "css" | "js"
        | "ts" | "rs" | "c" | "h" | "cpp" | "hpp" => Some("text/*"),
        "pdf" => Some("application/pdf"),
        "json" => Some("application/json"),
        _ => Option::None,
    }
}

fn sanitize_name(name: &str) -> String {
    if name.is_empty() {
        return "file".to_string();
    }
    let cleaned: String = name
        .chars()
        .map(|c| if c == '/' || c == '\\' || c == '\0' { '_' } else { c })
        .collect();
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        "file".to_string()
    } else {
        cleaned
    }
}

fn with_counter(name: &str, counter: usize) -> String {
    if counter == 0 {
        return name.to_string();
    }
    let slash = name.rfind('/');
    let base = slash.map(|i| &name[i + 1..]).unwrap_or(name);
    match base.rfind('.') {
        Some(dot) if dot > 0 => format!(
            "{}-{}{}",
            &base[..dot],
            counter,
            &base[dot..]
        ),
        _ => format!("{base}-{counter}"),
    }
}

fn reserve_unique_file(dir: &std::path::Path, name: &str) -> Option<PathBuf> {
    let clean = sanitize_name(name);
    for counter in 0..10000usize {
        let candidate = dir.join(if counter == 0 {
            clean.clone()
        } else {
            with_counter(&clean, counter)
        });
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(_) => return Some(candidate),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return Option::None,
        }
    }
    Option::None
}

fn delete_recursively(target: &std::path::Path) {
    if target.is_dir() {
        if let Ok(entries) = std::fs::read_dir(target) {
            for entry in entries.flatten() {
                delete_recursively(&entry.path());
            }
        }
        let _ = std::fs::remove_dir(target);
    } else if target.exists() {
        let _ = std::fs::remove_file(target);
    }
}

fn unique_token() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{nanos:x}-{:x}", NEXT.fetch_add(1, Ordering::SeqCst))
}


fn send_response(shared: &Arc<super::bridge::SharedState>, request_id: u64, code: i32, text: Option<String>) -> bool {
    shared.complete_dialog_request(
        request_id,
        DialogResponse {
            code,
            int_arg: 0,
            long_arg: 0,
            double_arg: 0.0,
            text,
        },
    )
}

fn start_file_request(
    backend: &mut AndroidBackend,
    request_id: u64,
    kind: i32,
    filter: &str,
) -> Result<(), String> {
    let Some(host) = backend.host.clone() else {
        return Err("no host".to_string());
    };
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
    host.ui_state
        .file_requests
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(
            request_code,
            FileRequestUi {
                kind,
                request_id,
            },
        );
    let result = host.call_ui(move |env, host| {
        let intent = if kind == 0 {
            let action_value = jstring(env, "android.intent.action.OPEN_DOCUMENT")?;
            let action_obj: JObject = action_value.into();
            let intent = new_object(
                env,
                "android/content/Intent",
                "(Ljava/lang/String;)V",
                &[JValue::Object(&action_obj)],
            )?;
            let category = jstring(env, "android.intent.category.OPENABLE")?;
            let category_obj: JObject = category.into();
            let _ = api::call_ignore(
                env,
                &intent,
                "android/content/Intent",
                "addCategory",
                "(Ljava/lang/String;)Landroid/content/Intent;",
                &[JValue::Object(&category_obj)],
            );
            let _ = api::call_ignore(
                env,
                &intent,
                "android/content/Intent",
                "addFlags",
                "(I)Landroid/content/Intent;",
                &[JValue::Int(1)],
            );
            let mime_all = jstring(env, "*/*")?;
            let mime_all_obj: JObject = mime_all.into();
            let _ = api::call_ignore(
                env,
                &intent,
                "android/content/Intent",
                "setType",
                "(Ljava/lang/String;)Landroid/content/Intent;",
                &[JValue::Object(&mime_all_obj)],
            );
            let extensions = parse_extensions(&filter);
            let mut mimes: Vec<String> = Vec::new();
            let mut all_known = !extensions.is_empty();
            for ext in &extensions {
                match mime_for_extension(ext) {
                    Some(mime) => {
                        if !mimes.iter().any(|m| m == mime) {
                            mimes.push(mime.to_string());
                        }
                    }
                    Option::None => {
                        all_known = false;
                        break;
                    }
                }
            }
            if all_known && !mimes.is_empty() {
                let array = string_array(env, &mimes)?;
                let extra = jstring(env, "android.intent.extra.MIME_TYPES")?;
                let extra_obj: JObject = extra.into();
                let _ = api::call_ignore(
                    env,
                    &intent,
                    "android/content/Intent",
                    "putExtra",
                    "(Ljava/lang/String;[Ljava/lang/String;)Landroid/content/Intent;",
                    &[JValue::Object(&extra_obj), JValue::Object(&array)],
                );
            }
            intent
        } else {
            let action_value = jstring(env, "android.intent.action.OPEN_DOCUMENT_TREE")?;
            let action_obj: JObject = action_value.into();
            let intent = new_object(
                env,
                "android/content/Intent",
                "(Ljava/lang/String;)V",
                &[JValue::Object(&action_obj)],
            )?;
            let _ = api::call_ignore(
                env,
                &intent,
                "android/content/Intent",
                "addFlags",
                "(I)Landroid/content/Intent;",
                &[JValue::Int(1)],
            );
            intent
        };
        api::call_void(
            env,
            host.activity.as_obj(),
            "android/app/Activity",
            "startActivityForResult",
            "(Landroid/content/Intent;I)V",
            &[JValue::Object(&intent), JValue::Int(request_code)],
        )
    });
    if let Err(err) = result {
        host.ui_state
            .file_requests
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&request_code);
        return Err(err);
    }
    Ok(())
}

pub(super) fn open_file(backend: &mut AndroidBackend, title: &str, filter: &str) -> Option<PathBuf> {
    if backend.snapshot_mode() {
        log_skip("open file dialog skipped");
        return Option::None;
    }
    let Some((_host, request_id)) = start_request(backend) else {
        return Option::None;
    };
    if let Err(err) = start_file_request(backend, request_id, 0, filter) {
        support::log_error(&format!("open file dialog failed: {err}"));
        cancel_request(backend, request_id);
        return Option::None;
    }
    let _ = title;
    let response = wait_response(backend, request_id)?;
    if response.code == 0 {
        return Option::None;
    }
    response
        .text
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
}

pub(super) fn pick_directory(backend: &mut AndroidBackend, title: &str) -> Option<PathBuf> {
    if backend.snapshot_mode() {
        log_skip("directory dialog skipped");
        return Option::None;
    }
    let Some((_host, request_id)) = start_request(backend) else {
        return Option::None;
    };
    if let Err(err) = start_file_request(backend, request_id, 1, "") {
        support::log_error(&format!("directory dialog failed: {err}"));
        cancel_request(backend, request_id);
        return Option::None;
    }
    let _ = title;
    let response = wait_response(backend, request_id)?;
    if response.code == 0 {
        return Option::None;
    }
    response
        .text
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
}

struct AndroidDirs {
    external_documents: Option<PathBuf>,
    external_root: Option<PathBuf>,
    internal_files: Option<PathBuf>,
}

fn android_dirs(host: &HostRuntime) -> Option<AndroidDirs> {
    host.call_ui(|env, host| {
        let get_dir = |env: &mut JNIEnv, call: &'static str, arg: Option<&str>| -> Option<PathBuf> {
            let result = if let Some(arg) = arg {
                let value = jstring(env, arg).ok()?;
                let obj: JObject = value.into();
                api::call_obj(
                    env,
                    host.activity.as_obj(),
                    "android/content/Context",
                    call,
                    "(Ljava/lang/String;)Ljava/io/File;",
                    &[JValue::Object(&obj)],
                )
            } else {
                api::call_obj(
                    env,
                    host.activity.as_obj(),
                    "android/content/Context",
                    call,
                    "(Ljava/lang/String;)Ljava/io/File;",
                    &[JValue::Object(&JObject::null())],
                )
            };
            let file = result.ok()?;
            let path = api::call_obj(env, &file, "java/io/File", "getAbsolutePath", "()Ljava/lang/String;", &[]).ok()?;
            to_string(env, &path).map(PathBuf::from)
        };
        let external_documents = get_dir(env, "getExternalFilesDir", Some("Documents"));
        let external_root = get_dir(env, "getExternalFilesDir", Option::None);
        let internal_files = api::call_obj(
            env,
            host.activity.as_obj(),
            "android/content/Context",
            "getFilesDir",
            "()Ljava/io/File;",
            &[],
        )
        .ok()
        .and_then(|file| {
            api::call_obj(env, &file, "java/io/File", "getAbsolutePath", "()Ljava/lang/String;", &[])
                .ok()
                .and_then(|path| to_string(env, &path))
                .map(PathBuf::from)
        });
        Ok(AndroidDirs {
            external_documents,
            external_root,
            internal_files,
        })
    })
    .ok()
}

pub(super) fn save_file(backend: &mut AndroidBackend, title: &str, filter: &str) -> Option<PathBuf> {
    if backend.snapshot_mode() {
        log_skip("save file dialog skipped");
        return Option::None;
    }
    if !backend.can_show_services_dialog() {
        return Option::None;
    }
    let host = backend.host.clone()?;
    let dirs = android_dirs(&host)?;
    let extensions = parse_extensions(filter);
    let cleaned: String = (title)
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, ' ' | '_' | '.' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let mut cleaned = cleaned.trim().to_string();
    while cleaned.starts_with('.') {
        cleaned.remove(0);
    }
    let stem = if cleaned.is_empty() {
        "Untitled".to_string()
    } else {
        cleaned
    };
    let filename = if extensions.is_empty() {
        stem
    } else {
        format!("{stem}.{}", extensions[0])
    };
    let clean = sanitize_name(&filename);
    let candidates = [dirs.external_documents, dirs.external_root, dirs.internal_files];
    for directory in candidates.into_iter().flatten() {
        if std::fs::create_dir_all(&directory).is_err() {
            continue;
        }
        if !directory.is_dir() {
            continue;
        }
        for counter in 0..10000usize {
            let candidate = directory.join(if counter == 0 {
                clean.clone()
            } else {
                with_counter(&clean, counter)
            });
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&candidate)
            {
                Ok(_) => return Some(candidate),
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(_) => break,
            }
        }
    }
    Option::None
}

// ---- Context menu / colour / font / input --------------------------------

pub(super) fn show_context_menu(backend: &mut AndroidBackend, items: &[MenuItem]) -> Option<usize> {
    if backend.snapshot_mode() {
        log_skip("context menu skipped");
        return Option::None;
    }
    let mut labels = Vec::new();
    let mut enabled = Vec::new();
    let mut original_indices = Vec::new();
    for (index, item) in items.iter().enumerate() {
        if item.separator {
            continue;
        }
        let has_action = item.action.as_deref().is_some_and(|name| !name.is_empty());
        let is_submenu = !item.children.is_empty();
        if item.label.is_empty() && !has_action && !is_submenu && item.checked.is_none() {
            continue;
        }
        let mut label = item.label.clone();
        if item.checked == Some(true) {
            label = format!("✓ {label}");
        }
        if is_submenu && !label.is_empty() {
            label.push_str(" ›");
        }
        labels.push(label);
        enabled.push(has_action && !is_submenu);
        original_indices.push(index.min(i32::MAX as usize) as i32);
    }
    if labels.is_empty() {
        return Option::None;
    }
    let Some((host, request_id)) = start_request(backend) else {
        return Option::None;
    };
    if let Err(err) = dialogs_ui::show_context_menu(
        &host,
        request_id,
        &labels,
        &enabled,
        &original_indices,
    ) {
        support::log_error(&format!("context menu dialog failed: {err}"));
        cancel_request(backend, request_id);
        return Option::None;
    }
    let response = wait_response(backend, request_id)?;
    if response.code == 0 || response.int_arg < 0 {
        return Option::None;
    }
    let selected = response.int_arg as usize;
    (selected < items.len()).then_some(selected)
}

fn color_to_wire(color: Color) -> (i32, i32) {
    match color {
        Color::Inherit => (0, 0),
        Color::Black => (1, 0),
        Color::White => (2, 0),
        Color::Red => (3, 0),
        Color::Green => (4, 0),
        Color::Blue => (5, 0),
        Color::Custom(r, g, b) => {
            let rgb = ((r as i32) << 16) | ((g as i32) << 8) | b as i32;
            (6, rgb)
        }
    }
}

fn color_from_wire(kind: i32, rgb: i64) -> Option<Color> {
    match kind {
        0 => Some(Color::Inherit),
        1 => Some(Color::Black),
        2 => Some(Color::White),
        3 => Some(Color::Red),
        4 => Some(Color::Green),
        5 => Some(Color::Blue),
        6 => {
            let bits = rgb.max(0) as u32;
            Some(Color::Custom(
                ((bits >> 16) & 0xff) as u8,
                ((bits >> 8) & 0xff) as u8,
                (bits & 0xff) as u8,
            ))
        }
        _ => Option::None,
    }
}

pub(super) fn color_dialog(backend: &mut AndroidBackend, initial: Color) -> Option<Color> {
    if backend.snapshot_mode() {
        log_skip("colour dialog skipped");
        return Option::None;
    }
    let (initial_kind, initial_rgb) = color_to_wire(initial);
    let Some((host, request_id)) = start_request(backend) else {
        return Option::None;
    };
    if let Err(err) = dialogs_ui::show_color(&host, request_id, initial_kind, initial_rgb) {
        support::log_error(&format!("colour dialog failed: {err}"));
        cancel_request(backend, request_id);
        return Option::None;
    }
    let response = wait_response(backend, request_id)?;
    if response.code == 0 {
        return Option::None;
    }
    color_from_wire(response.int_arg, response.long_arg)
}

pub(super) fn font_dialog(backend: &mut AndroidBackend, initial: Font) -> Option<Font> {
    if backend.snapshot_mode() {
        log_skip("font dialog skipped");
        return Option::None;
    }
    let Some((host, request_id)) = start_request(backend) else {
        return Option::None;
    };
    if let Err(err) = dialogs_ui::show_font(
        &host,
        request_id,
        &initial.family,
        initial.point_size,
        initial.bold,
        initial.italic,
        initial.underline,
        initial.strikeout,
    ) {
        support::log_error(&format!("font dialog failed: {err}"));
        cancel_request(backend, request_id);
        return Option::None;
    }
    let response = wait_response(backend, request_id)?;
    if response.code == 0 {
        return Option::None;
    }
    let flags = response.int_arg;
    let point_size = response.long_arg;
    let family = response
        .text
        .filter(|family| !family.is_empty())
        .unwrap_or_else(|| initial.family.clone());
    Some(Font {
        family,
        point_size: if (1..=512).contains(&point_size) {
            point_size as i32
        } else {
            initial.point_size
        },
        bold: flags & 1 != 0,
        italic: flags & 2 != 0,
        underline: flags & 4 != 0,
        strikeout: flags & 8 != 0,
    })
}

pub(super) fn input_text(
    backend: &mut AndroidBackend,
    title: &str,
    label: &str,
    initial: &str,
    password: bool,
) -> Option<String> {
    if backend.snapshot_mode() {
        log_skip("text input skipped");
        return Option::None;
    }
    let Some((host, request_id)) = start_request(backend) else {
        return Option::None;
    };
    if let Err(err) = dialogs_ui::show_input_text(&host, request_id, title, label, initial, password) {
        support::log_error(&format!("input_text dialog failed: {err}"));
        cancel_request(backend, request_id);
        return Option::None;
    }
    let response = wait_response(backend, request_id)?;
    (response.code != 0).then_some(response.text.unwrap_or_default())
}

pub(super) fn input_int(
    backend: &mut AndroidBackend,
    title: &str,
    label: &str,
    initial: i64,
    min: i64,
    max: i64,
    step: i64,
) -> Option<i64> {
    if backend.snapshot_mode() {
        log_skip("integer input skipped");
        return Option::None;
    }
    let _ = step;
    let Some((host, request_id)) = start_request(backend) else {
        return Option::None;
    };
    if let Err(err) = dialogs_ui::show_input_int(&host, request_id, title, label, initial, min, max) {
        support::log_error(&format!("input_int dialog failed: {err}"));
        cancel_request(backend, request_id);
        return Option::None;
    }
    let response = wait_response(backend, request_id)?;
    if response.code == 0 {
        return Option::None;
    }
    let value = if min <= max {
        response.long_arg.clamp(min, max)
    } else {
        response.long_arg
    };
    Some(value)
}

pub(super) fn input_double(
    backend: &mut AndroidBackend,
    title: &str,
    label: &str,
    initial: f64,
    min: f64,
    max: f64,
    decimals: i32,
) -> Option<f64> {
    if backend.snapshot_mode() {
        log_skip("number input skipped");
        return Option::None;
    }
    let Some((host, request_id)) = start_request(backend) else {
        return Option::None;
    };
    if let Err(err) =
        dialogs_ui::show_input_double(&host, request_id, title, label, initial, min, max, decimals)
    {
        support::log_error(&format!("input_double dialog failed: {err}"));
        cancel_request(backend, request_id);
        return Option::None;
    }
    let response = wait_response(backend, request_id)?;
    if response.code == 0 {
        return Option::None;
    }
    let mut value = response.double_arg;
    if !value.is_finite() {
        value = initial;
    }
    if min.is_finite() && max.is_finite() && min <= max {
        value = value.clamp(min, max);
    }
    Some(value)
}

pub(super) fn input_item(
    backend: &mut AndroidBackend,
    title: &str,
    label: &str,
    items: &[String],
    current: usize,
    editable: bool,
) -> Option<usize> {
    if backend.snapshot_mode() {
        log_skip("item input skipped");
        return Option::None;
    }
    if items.is_empty() {
        return Option::None;
    }
    let Some((host, request_id)) = start_request(backend) else {
        return Option::None;
    };
    let current = current.min(i32::MAX as usize) as i32;
    if let Err(err) = dialogs_ui::show_input_item(
        &host,
        request_id,
        title,
        label,
        items,
        current,
        editable,
    ) {
        support::log_error(&format!("input_item dialog failed: {err}"));
        cancel_request(backend, request_id);
        return Option::None;
    }
    let response = wait_response(backend, request_id)?;
    if response.code == 0 || response.int_arg < 0 {
        return Option::None;
    }
    let index = response.int_arg as usize;
    (index < items.len()).then_some(index)
}

// ---- Progress dialogs ------------------------------------------------------

pub(super) fn progress_open(
    backend: &mut AndroidBackend,
    title: &str,
    label: &str,
    min: i64,
    max: i64,
    cancelable: bool,
) -> u64 {
    if backend.snapshot_mode() {
        log_skip("progress dialog skipped");
        return 0;
    }
    if !backend.can_show_services_dialog() {
        return 0;
    }
    let Some(host) = backend.host.clone() else {
        return 0;
    };
    let id = backend.next_progress_dialog_id();
    if !backend.shared.register_progress(id) {
        return 0;
    }
    dialogs_ui::cancel_pending_progress(&host, id);
    match dialogs_ui::open_progress(&host, id, title, label, min, max, cancelable) {
        Ok(true) => id,
        Ok(false) => {
            let _ = dialogs_ui::close_progress(&host, id);
            let _ = backend.shared.close_progress(id);
            support::log_warn("progress dialog did not show");
            0
        }
        Err(err) => {
            let _ = dialogs_ui::close_progress(&host, id);
            let _ = backend.shared.close_progress(id);
            support::log_error(&format!("progress dialog open failed: {err}"));
            0
        }
    }
}

pub(super) fn progress_set_value(backend: &mut AndroidBackend, id: u64, value: i64, label: &str) {
    if backend.snapshot_mode() || id == 0 {
        return;
    }
    if let Some(host) = backend.host.as_ref() {
        dialogs_ui::set_progress_value(host, id, value, label);
    }
}

pub(super) fn progress_cancelled(backend: &AndroidBackend, id: u64) -> bool {
    if backend.snapshot_mode() || id == 0 {
        return false;
    }
    backend.shared.progress_is_cancelled(id)
}

pub(super) fn progress_close(backend: &mut AndroidBackend, id: u64) -> bool {
    if backend.snapshot_mode() || id == 0 {
        return false;
    }
    let java_cancelled = backend
        .host
        .as_ref()
        .and_then(|host| match dialogs_ui::close_progress(host, id) {
            Ok(value) => Some(value),
            Err(err) => {
                support::log_warn(&format!("closeProgressDialog failed: {err}"));
                Option::None
            }
        })
        .unwrap_or(false);
    let local_cancelled = backend.shared.close_progress(id);
    local_cancelled || java_cancelled
}

// ---- Teardown / activity results ------------------------------------------

pub(super) fn handle_destroy(host: &HostRuntime) {
    dialogs_ui::teardown_progress(host);
    let requests: Vec<FileRequestUi> = {
        let mut requests = host
            .ui_state
            .file_requests
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        requests.drain().map(|(_, request)| request).collect()
    };
    for request in requests {
        send_response(&host.shared, request.request_id, 0, Option::None);
    }
    let copies: Vec<(u64, Arc<AtomicBool>)> = {
        let mut copies = host
            .ui_state
            .file_copies
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        copies.drain().collect()
    };
    for (request_id, cancel) in copies {
        cancel.store(true, Ordering::SeqCst);
        send_response(&host.shared, request_id, 0, Option::None);
    }
}

pub(super) fn handle_activity_result(
    host: &Arc<HostRuntime>,
    request_code: i32,
    result_code: i32,
    uri: Option<String>,
) {
    let request = host
        .ui_state
        .file_requests
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&request_code);
    let Some(request) = request else {
        return;
    };
    let Some(uri) = uri else {
        send_response(&host.shared, request.request_id, 0, Option::None);
        return;
    };
    if result_code != -1 {
        send_response(&host.shared, request.request_id, 0, Option::None);
        return;
    }
    let cancel = Arc::new(AtomicBool::new(false));
    host.ui_state
        .file_copies
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(request.request_id, Arc::clone(&cancel));
    let vm = match unsafe { jni::JavaVM::from_raw(host.vm.get_java_vm_pointer()) } {
        Ok(vm) => vm,
        Err(err) => {
            support::log_error(&format!("dialog copy JavaVM handle failed: {err}"));
            host.ui_state
                .file_copies
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&request.request_id);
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
    let spawn = std::thread::Builder::new()
        .name("rsfusion-dialog-io".to_string())
        .spawn(move || {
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
            let cancelled = cancel_for_thread.load(Ordering::SeqCst)
                || !shared_is_active(&shared)
                || host_for_copy.shared.is_quit_requested()
                || host_for_copy.shared.is_finished();
            if cancelled {
                if let Some(path) = result.as_deref() {
                    delete_recursively(std::path::Path::new(path));
                }
                send_response(&shared, request_id, 0, Option::None);
            } else {
                match result {
                    Some(path) => {
                        if !send_response(&shared, request_id, 1, Some(path.clone())) {
                            delete_recursively(std::path::Path::new(&path));
                        }
                    }
                    Option::None => {
                        send_response(&shared, request_id, 0, Option::None);
                    }
                }
            }
            host_for_copy
                .ui_state
                .file_copies
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&request_id);
        });
    if spawn.is_err() {
        host.ui_state
            .file_copies
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&request.request_id);
        send_response(&host.shared, request.request_id, 0, Option::None);
    }
}

fn shared_is_active(shared: &Arc<super::bridge::SharedState>) -> bool {
    !shared.is_quit_requested() && !shared.is_finished()
}

fn copy_document(
    env: &mut JNIEnv,
    activity: &GlobalRef,
    uri_text: &str,
    kind: i32,
    cancel: &Arc<AtomicBool>,
) -> Option<String> {
    let app = api::call_obj(
        env,
        activity.as_obj(),
        "android/content/ContextWrapper",
        "getApplicationContext",
        "()Landroid/content/Context;",
        &[],
    )
    .ok()?;
    let resolver = api::call_obj(
        env,
        &app,
        "android/content/Context",
        "getContentResolver",
        "()Landroid/content/ContentResolver;",
        &[],
    )
    .ok()?;
    let cache_file = api::call_obj(env, &app, "android/content/Context", "getCacheDir", "()Ljava/io/File;", &[]).ok()?;
    let cache_path_obj = api::call_obj(
        env,
        &cache_file,
        "java/io/File",
        "getAbsolutePath",
        "()Ljava/lang/String;",
        &[],
    )
    .ok()?;
    let cache_path = to_string(env, &cache_path_obj)?;
    let cache_root = PathBuf::from(cache_path);
    let uri_text_obj = jobj_str(env, uri_text).ok()?;
    let uri = call_static_method(
        env,
        "android/net/Uri",
        "parse",
        "(Ljava/lang/String;)Landroid/net/Uri;",
        &[JValue::Object(&uri_text_obj)],
    )
    .ok()
    .and_then(|v| ret_object(v).ok())?;
    let picked = cache_root.join("rsfusion-dialogs/picked");
    std::fs::create_dir_all(&picked).ok()?;
    let staging_base = cache_root.join("rsfusion-dialogs/staging");
    std::fs::create_dir_all(&staging_base).ok()?;
    let staging = staging_base.join(unique_token());
    std::fs::create_dir_all(&staging).ok()?;
    let result = if kind == 0 {
        copy_open_document(env, &resolver, &uri, &picked, &staging, cancel)
    } else {
        copy_document_tree(env, &resolver, &uri, &picked, &staging, cancel)
    };
    delete_recursively(&staging);
    result.map(|path| path.to_string_lossy().into_owned())
}

fn open_input_stream<'local>(
    env: &mut JNIEnv<'local>,
    resolver: &JObject<'_>,
    uri: &JObject<'_>,
) -> Option<JObject<'local>> {
    api::call_obj(
        env,
        resolver,
        "android/content/ContentResolver",
        "openInputStream",
        "(Landroid/net/Uri;)Ljava/io/InputStream;",
        &[JValue::Object(uri)],
    )
    .ok()
    .filter(|stream| !stream.is_null())
}

fn copy_stream(
    env: &mut JNIEnv,
    resolver: &JObject<'_>,
    uri: &JObject<'_>,
    destination: &std::path::Path,
    cancel: &Arc<AtomicBool>,
) -> Option<()> {
    let stream = open_input_stream(env, resolver, uri)?;
    let mut output = std::fs::File::create(destination).ok()?;
    let chunk = 65536usize;
    let array = env.new_byte_array(chunk as i32).ok()?;
    let mut buffer: Vec<i8> = vec![0; chunk];
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Option::None;
        }
        let read = ret_int(
            call_method(
                env,
                &stream,
                "java/io/InputStream",
                "read",
                "([BII)I",
                &[
                    JValue::Object(&array),
                    JValue::Int(0),
                    JValue::Int(chunk as i32),
                ],
            )
            .ok()?,
        )
        .ok()?;
        if read < 0 {
            break;
        }
        if read == 0 {
            continue;
        }
        env.get_byte_array_region(&array, 0, &mut buffer[..read as usize])
            .ok()?;
        let bytes: Vec<u8> = buffer[..read as usize]
            .iter()
            .map(|value| *value as u8)
            .collect();
        use std::io::Write;
        output.write_all(&bytes).ok()?;
    }
    use std::io::Write;
    output.flush().ok()?;
    let _ = call_method(env, &stream, "java/io/InputStream", "close", "()V", &[]);
    Some(())
}

fn display_name(env: &mut JNIEnv, resolver: &JObject<'_>, uri: &JObject<'_>) -> String {
    let projection = match string_array(env, &["_display_name".to_string()]) {
        Ok(array) => array,
        Err(_) => return "file".to_string(),
    };
    let cursor = api::call_obj(
        env,
        resolver,
        "android/content/ContentResolver",
        "query",
        "(Landroid/net/Uri;[Ljava/lang/String;Ljava/lang/String;[Ljava/lang/String;Ljava/lang/String;)Landroid/database/Cursor;",
        &[
            JValue::Object(uri),
            JValue::Object(&projection),
            JValue::Object(&JObject::null()),
            JValue::Object(&JObject::null()),
            JValue::Object(&JObject::null()),
        ],
    );
    let mut name = Option::None;
    if let Ok(cursor) = cursor {
        if !cursor.is_null() {
            if api::call_bool(env, &cursor, "android/database/Cursor", "moveToFirst", "()Z", &[]).unwrap_or(false) {
                let index_name = jstring(env, "_display_name").ok();
                if let Some(index_name) = index_name {
                    let index_obj: JObject = index_name.into();
                    if let Ok(index) = api::call_i32(
                        env,
                        &cursor,
                        "android/database/Cursor",
                        "getColumnIndex",
                        "(Ljava/lang/String;)I",
                        &[JValue::Object(&index_obj)],
                    ) {
                        if index >= 0 {
                            if let Ok(value) = api::call_obj(
                                env,
                                &cursor,
                                "android/database/Cursor",
                                "getString",
                                "(I)Ljava/lang/String;",
                                &[JValue::Int(index)],
                            ) {
                                if let Some(text) = to_string(env, &value) {
                                    if !text.is_empty() {
                                        name = Some(sanitize_name(&text));
                                    }
                                }
                            }
                        }
                    }
                }
            }
            let _ = api::call_void(env, &cursor, "android/database/Cursor", "close", "()V", &[]);
        }
    }
    if let Some(name) = name {
        return name;
    }
    if let Ok(last) = api::call_obj(
        env,
        uri,
        "android/net/Uri",
        "getLastPathSegment",
        "()Ljava/lang/String;",
        &[],
    ) {
        if let Some(text) = to_string(env, &last) {
            if !text.is_empty() {
                return sanitize_name(&text);
            }
        }
    }
    "file".to_string()
}

fn copy_open_document(
    env: &mut JNIEnv,
    resolver: &JObject<'_>,
    uri: &JObject<'_>,
    picked: &std::path::Path,
    staging: &std::path::Path,
    cancel: &Arc<AtomicBool>,
) -> Option<PathBuf> {
    let name = display_name(env, resolver, uri);
    let staged_file = staging.join(&name);
    copy_stream(env, resolver, uri, &staged_file, cancel)?;
    if cancel.load(Ordering::SeqCst) {
        return Option::None;
    }
    let reserved = reserve_unique_file(picked, &name)?;
    if std::fs::rename(&staged_file, &reserved).is_err() {
        if std::fs::copy(&staged_file, &reserved).is_err() {
            let _ = std::fs::remove_file(&reserved);
            return Option::None;
        }
    }
    Some(reserved)
}

struct TreeChild {
    document_id: String,
    name: String,
    directory: bool,
}

const MAX_TREE_DEPTH: usize = 64;
const MAX_TREE_DOCUMENTS: usize = 10000;

fn cursor_string(env: &mut JNIEnv, cursor: &JObject<'_>, index: i32) -> Option<String> {
    if index < 0 {
        return Option::None;
    }
    local_frame(env, |env| {
        api::call_obj(
            env,
            cursor,
            "android/database/Cursor",
            "getString",
            "(I)Ljava/lang/String;",
            &[JValue::Int(index)],
        )
        .ok()
        .and_then(|value| to_string(env, &value))
    })
}

fn copy_tree_document(
    env: &mut JNIEnv,
    resolver: &JObject<'_>,
    tree_uri: &JObject<'_>,
    document_id: &str,
    directory: &std::path::Path,
    cancel: &Arc<AtomicBool>,
    visited: &mut HashSet<String>,
    depth: usize,
    document_count: &mut usize,
) -> bool {
    if depth > MAX_TREE_DEPTH || document_id.is_empty() {
        return false;
    }
    if !visited.insert(document_id.to_string()) {
        support::log_warn("directory copy cycle or duplicate document id detected");
        return false;
    }
    *document_count += 1;
    if *document_count > MAX_TREE_DOCUMENTS {
        support::log_warn("directory copy document limit exceeded");
        return false;
    }
    let children = match local_frame(env, |env| -> Option<Vec<TreeChild>> {
        let document_value = jstring(env, document_id).ok()?.into();
        let children_uri = call_static_method(
            env,
            "android/provider/DocumentsContract",
            "buildChildDocumentsUriUsingTree",
            "(Landroid/net/Uri;Ljava/lang/String;)Landroid/net/Uri;",
            &[JValue::Object(tree_uri), JValue::Object(&document_value)],
        )
        .and_then(ret_object)
        .ok()?;
        let projection = string_array(
            env,
            &[
                "document_id".to_string(),
                "_display_name".to_string(),
                "mime_type".to_string(),
            ],
        )
        .ok()?;
        let cursor = api::call_obj(
            env,
            resolver,
            "android/content/ContentResolver",
            "query",
            "(Landroid/net/Uri;[Ljava/lang/String;Ljava/lang/String;[Ljava/lang/String;Ljava/lang/String;)Landroid/database/Cursor;",
            &[
                JValue::Object(&children_uri),
                JValue::Object(&projection),
                JValue::Object(&JObject::null()),
                JValue::Object(&JObject::null()),
                JValue::Object(&JObject::null()),
            ],
        )
        .ok()
        .filter(|cursor| !cursor.is_null())?;
        let id_index = {
            let s = jstring(env, "document_id").ok()?.into();
            api::call_i32(env, &cursor, "android/database/Cursor", "getColumnIndex", "(Ljava/lang/String;)I", &[JValue::Object(&s)]).unwrap_or(-1)
        };
        let name_index = {
            let s = jstring(env, "_display_name").ok()?.into();
            api::call_i32(env, &cursor, "android/database/Cursor", "getColumnIndex", "(Ljava/lang/String;)I", &[JValue::Object(&s)]).unwrap_or(-1)
        };
        let mime_index = {
            let s = jstring(env, "mime_type").ok()?.into();
            api::call_i32(env, &cursor, "android/database/Cursor", "getColumnIndex", "(Ljava/lang/String;)I", &[JValue::Object(&s)]).unwrap_or(-1)
        };
        if id_index < 0 {
            let _ = api::call_void(env, &cursor, "android/database/Cursor", "close", "()V", &[]);
            return None;
        }
        let mut children: Vec<TreeChild> = Vec::new();
        loop {
            if cancel.load(Ordering::SeqCst) {
                let _ = api::call_void(env, &cursor, "android/database/Cursor", "close", "()V", &[]);
                return None;
            }
            let has_next = api::call_bool(env, &cursor, "android/database/Cursor", "moveToNext", "()Z", &[]).unwrap_or(false);
            if !has_next {
                break;
            }
            let Some(child_id) = cursor_string(env, &cursor, id_index) else {
                continue;
            };
            if child_id.is_empty() {
                continue;
            }
            let name = cursor_string(env, &cursor, name_index).unwrap_or_default();
            let mime = cursor_string(env, &cursor, mime_index).unwrap_or_default();
            children.push(TreeChild {
                document_id: child_id,
                name,
                directory: mime == "vnd.android.document/directory",
            });
            if *document_count + children.len() > MAX_TREE_DOCUMENTS {
                let _ = api::call_void(env, &cursor, "android/database/Cursor", "close", "()V", &[]);
                return None;
            }
        }
        let _ = api::call_void(env, &cursor, "android/database/Cursor", "close", "()V", &[]);
        Some(children)
    }) {
        Some(children) => children,
        None => return false,
    };
    for child in children {
        if cancel.load(Ordering::SeqCst) {
            return false;
        }
        let safe_name = sanitize_name(if child.name.is_empty() { "item" } else { &child.name });
        if child.directory {
            let mut child_dir = directory.join(&safe_name);
            let mut suffix = 1usize;
            while child_dir.exists() {
                child_dir = directory.join(with_counter(&safe_name, suffix));
                suffix += 1;
            }
            if std::fs::create_dir_all(&child_dir).is_err() {
                return false;
            }
            if !copy_tree_document(
                env,
                resolver,
                tree_uri,
                &child.document_id,
                &child_dir,
                cancel,
                visited,
                depth + 1,
                document_count,
            ) {
                return false;
            }
        } else {
            if !visited.insert(child.document_id.clone()) {
                support::log_warn("directory copy cycle or duplicate document id detected");
                return false;
            }
            *document_count += 1;
            if *document_count > MAX_TREE_DOCUMENTS {
                support::log_warn("directory copy document limit exceeded");
                return false;
            }
            let mut child_file = directory.join(&safe_name);
            let mut suffix = 1usize;
            while child_file.exists() {
                child_file = directory.join(with_counter(&safe_name, suffix));
                suffix += 1;
            }
            let copied = local_frame(env, |env| {
                let child_doc_value: JObject = match jstring(env, &child.document_id) {
                    Ok(s) => s.into(),
                    Err(_) => return false,
                };
                let child_uri = match call_static_method(
                    env,
                    "android/provider/DocumentsContract",
                    "buildDocumentUriUsingTree",
                    "(Landroid/net/Uri;Ljava/lang/String;)Landroid/net/Uri;",
                    &[JValue::Object(tree_uri), JValue::Object(&child_doc_value)],
                )
                .and_then(ret_object)
                {
                    Ok(uri) => uri,
                    Err(_) => return false,
                };
                copy_stream(env, resolver, &child_uri, &child_file, cancel).is_some()
            });
            if !copied {
                return false;
            }
        }
    }
    true
}

fn copy_document_tree(
    env: &mut JNIEnv,
    resolver: &JObject<'_>,
    tree_uri: &JObject<'_>,
    picked: &std::path::Path,
    staging: &std::path::Path,
    cancel: &Arc<AtomicBool>,
) -> Option<PathBuf> {
    let root_id = call_static_method(
        env,
        "android/provider/DocumentsContract",
        "getTreeDocumentId",
        "(Landroid/net/Uri;)Ljava/lang/String;",
        &[JValue::Object(tree_uri)],
    )
    .ok()
    .and_then(|v| ret_object(v).ok())
    .and_then(|obj| to_string(env, &obj))?;
    if root_id.is_empty() {
        return Option::None;
    }
    let staged_root = staging.join("folder");
    std::fs::create_dir_all(&staged_root).ok()?;
    let mut visited = HashSet::new();
    let mut document_count = 0usize;
    if !copy_tree_document(
        env,
        resolver,
        tree_uri,
        &root_id,
        &staged_root,
        cancel,
        &mut visited,
        0,
        &mut document_count,
    ) {
        return Option::None;
    }
    if cancel.load(Ordering::SeqCst) {
        return Option::None;
    }
    for _ in 0..32 {
        let unique = format!("folder-{}", &unique_token().chars().filter(|c| c.is_ascii_alphanumeric()).take(12).collect::<String>());
        let destination = picked.join(unique);
        if destination.exists() {
            continue;
        }
        if std::fs::rename(&staged_root, &destination).is_ok() {
            return Some(destination);
        }
        if destination.exists() {
            continue;
        }
        break;
    }
    Option::None
}

fn jobj_str<'local>(env: &mut JNIEnv<'local>, text: &str) -> Result<JObject<'local>, String> {
    Ok(jstring(env, text)?.into())
}
