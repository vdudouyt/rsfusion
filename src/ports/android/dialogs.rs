//! Real synchronous native Android Services dialogs and modeless progress
//! dialogs.
//!
//! The Rust core thread never blocks the Java UI thread. Each synchronous
//! request gets a unique id registered in `SharedState`; Java shows an
//! `AlertDialog` (or launches a file/document picker) and posts exactly one
//! response through a session-filtered, panic-guarded JNI callback. The Rust
//! thread waits on the shared condition variable, ignoring stale responses and
//! waking as cancelled when the host quits or tears down.
//!
//! In snapshot mode every blocking dialog/context menu/file picker skips and
//! returns its default value, and `msgbox` only logs, mirroring the iOS port.

use super::bridge::{DialogResponse, HostRuntime};
use super::{support, AndroidBackend};
use crate::menu::MenuItem;
use crate::ports::MsgBoxKind;
use crate::types::{Color, Font};
use std::path::PathBuf;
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
    if let Err(err) = host.show_msgbox_dialog(request_id, kind_code, title, msg) {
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
    if let Err(err) = host.show_confirm_dialog(request_id, title, msg) {
        support::log_error(&format!("confirm dialog failed: {err}"));
        cancel_request(backend, request_id);
        return false;
    }
    wait_response(backend, request_id).is_some_and(|response| response.code != 0)
}

pub(super) fn open_file(backend: &mut AndroidBackend, title: &str, filter: &str) -> Option<PathBuf> {
    if backend.snapshot_mode() {
        log_skip("open file dialog skipped");
        return None;
    }
    let Some((host, request_id)) = start_request(backend) else {
        return None;
    };
    if let Err(err) = host.open_file_dialog(request_id, title, filter) {
        support::log_error(&format!("open file dialog failed: {err}"));
        cancel_request(backend, request_id);
        return None;
    }
    let response = wait_response(backend, request_id)?;
    if response.code == 0 {
        return None;
    }
    response
        .text
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
}

pub(super) fn save_file(backend: &mut AndroidBackend, title: &str, filter: &str) -> Option<PathBuf> {
    if backend.snapshot_mode() {
        log_skip("save file dialog skipped");
        return None;
    }
    let Some((host, request_id)) = start_request(backend) else {
        return None;
    };
    if let Err(err) = host.save_file_dialog(request_id, title, filter) {
        support::log_error(&format!("save file dialog failed: {err}"));
        cancel_request(backend, request_id);
        return None;
    }
    let response = wait_response(backend, request_id)?;
    if response.code == 0 {
        return None;
    }
    response
        .text
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
}

pub(super) fn pick_directory(backend: &mut AndroidBackend, title: &str) -> Option<PathBuf> {
    if backend.snapshot_mode() {
        log_skip("directory dialog skipped");
        return None;
    }
    let Some((host, request_id)) = start_request(backend) else {
        return None;
    };
    if let Err(err) = host.pick_directory_dialog(request_id, title) {
        support::log_error(&format!("directory dialog failed: {err}"));
        cancel_request(backend, request_id);
        return None;
    }
    let response = wait_response(backend, request_id)?;
    if response.code == 0 {
        return None;
    }
    response
        .text
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
}

pub(super) fn show_context_menu(backend: &mut AndroidBackend, items: &[MenuItem]) -> Option<usize> {
    if backend.snapshot_mode() {
        log_skip("context menu skipped");
        return None;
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
        original_indices.push(index);
    }
    if labels.is_empty() {
        return None;
    }
    let Some((host, request_id)) = start_request(backend) else {
        return None;
    };
    if let Err(err) = host.show_context_menu_dialog(
        request_id,
        &labels,
        &enabled,
        &original_indices,
    ) {
        support::log_error(&format!("context menu dialog failed: {err}"));
        cancel_request(backend, request_id);
        return None;
    }
    let response = wait_response(backend, request_id)?;
    if response.code == 0 || response.int_arg < 0 {
        return None;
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
        _ => None,
    }
}

pub(super) fn color_dialog(backend: &mut AndroidBackend, initial: Color) -> Option<Color> {
    if backend.snapshot_mode() {
        log_skip("colour dialog skipped");
        return None;
    }
    let (initial_kind, initial_rgb) = color_to_wire(initial);
    let Some((host, request_id)) = start_request(backend) else {
        return None;
    };
    if let Err(err) = host.show_color_dialog(request_id, initial_kind, initial_rgb) {
        support::log_error(&format!("colour dialog failed: {err}"));
        cancel_request(backend, request_id);
        return None;
    }
    let response = wait_response(backend, request_id)?;
    if response.code == 0 {
        return None;
    }
    color_from_wire(response.int_arg, response.long_arg)
}

pub(super) fn font_dialog(backend: &mut AndroidBackend, initial: Font) -> Option<Font> {
    if backend.snapshot_mode() {
        log_skip("font dialog skipped");
        return None;
    }
    let Some((host, request_id)) = start_request(backend) else {
        return None;
    };
    if let Err(err) = host.show_font_dialog(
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
        return None;
    }
    let response = wait_response(backend, request_id)?;
    if response.code == 0 {
        return None;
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
        return None;
    }
    let Some((host, request_id)) = start_request(backend) else {
        return None;
    };
    if let Err(err) = host.show_input_text_dialog(request_id, title, label, initial, password) {
        support::log_error(&format!("input_text dialog failed: {err}"));
        cancel_request(backend, request_id);
        return None;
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
        return None;
    }
    let Some((host, request_id)) = start_request(backend) else {
        return None;
    };
    if let Err(err) =
        host.show_input_int_dialog(request_id, title, label, initial, min, max, step)
    {
        support::log_error(&format!("input_int dialog failed: {err}"));
        cancel_request(backend, request_id);
        return None;
    }
    let response = wait_response(backend, request_id)?;
    if response.code == 0 {
        return None;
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
        return None;
    }
    let Some((host, request_id)) = start_request(backend) else {
        return None;
    };
    if let Err(err) =
        host.show_input_double_dialog(request_id, title, label, initial, min, max, decimals)
    {
        support::log_error(&format!("input_double dialog failed: {err}"));
        cancel_request(backend, request_id);
        return None;
    }
    let response = wait_response(backend, request_id)?;
    if response.code == 0 {
        return None;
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
        return None;
    }
    if items.is_empty() {
        return None;
    }
    let Some((host, request_id)) = start_request(backend) else {
        return None;
    };
    if let Err(err) =
        host.show_input_item_dialog(request_id, title, label, items, current, editable)
    {
        support::log_error(&format!("input_item dialog failed: {err}"));
        cancel_request(backend, request_id);
        return None;
    }
    let response = wait_response(backend, request_id)?;
    if response.code == 0 || response.int_arg < 0 {
        return None;
    }
    let index = response.int_arg as usize;
    (index < items.len()).then_some(index)
}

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
    // Register before Java shows the dialog so an immediate Cancel/back
    // callback arriving from the UI thread is accepted instead of rejected as
    // stale. Roll back local state on any show failure and ask Java to dismiss
    // any partially-created dialog.
    if !backend.shared.register_progress(id) {
        return 0;
    }
    match host.open_progress_dialog(id, title, label, min, max, cancelable) {
        Ok(true) => id,
        Ok(false) => {
            let _ = host.close_progress_dialog(id);
            let _ = backend.shared.close_progress(id);
            support::log_warn("openProgressDialog did not show a dialog");
            0
        }
        Err(err) => {
            let _ = host.close_progress_dialog(id);
            let _ = backend.shared.close_progress(id);
            support::log_error(&format!("openProgressDialog failed: {err}"));
            0
        }
    }
}

pub(super) fn progress_set_value(backend: &mut AndroidBackend, id: u64, value: i64, label: &str) {
    if backend.snapshot_mode() || id == 0 {
        return;
    }
    if let Some(host) = backend.host.as_ref() {
        if let Err(err) = host.set_progress_dialog_value(id, value, label) {
            support::log_error(&format!("setProgressDialogValue failed: {err}"));
        }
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
        .and_then(|host| match host.close_progress_dialog(id) {
            Ok(value) => Some(value),
            Err(err) => {
                support::log_warn(&format!("closeProgressDialog failed: {err}"));
                None
            }
        })
        .unwrap_or(false);
    let local_cancelled = backend.shared.close_progress(id);
    local_cancelled || java_cancelled
}
