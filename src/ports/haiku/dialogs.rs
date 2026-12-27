//! Standard native dialogs and services on Haiku.
//!
//! Blocking dialogs run on the Rust main thread while pumping the shim's event
//! queue and the active tree's Tick, and are skipped in snapshot mode. Custom
//! colour/font/input prompts are implemented in `haiku_shim.cpp` as native
//! modal `BWindow`s and report completion through `RSF_EV_DIALOG_DONE`.

use super::ffi::*;
use super::support;
use super::HaikuBackend;
use crate::menu::MenuItem;
use crate::ports::MsgBoxKind;
use crate::types::{Color, Font};
use std::os::raw::c_char;
use std::path::PathBuf;

pub(super) fn current_top_window(backend: &HaikuBackend) -> u64 {
    backend
        .window_stack
        .last()
        .map(|entry| entry.handle)
        .unwrap_or(backend.main_window)
}

pub(super) fn is_snapshot(backend: &HaikuBackend) -> bool {
    backend.snapshot_path.is_some()
}

fn handle_dialog_event(backend: &mut HaikuBackend, event: HaikuEvent) {
    match event.kind {
        RSF_EV_DIALOG_DONE => {
            backend.service_done.insert(event.node, event.flags != 0);
        }
        _ => backend.handle_native_event(event),
    }
}

pub(super) fn wait_for_token(backend: &mut HaikuBackend, token: u64) -> bool {
    let mut result = false;
    let mut done = false;
    while !done && !backend.quitting && !backend.dropping {
        backend.pump_app_messages();
        backend.pump_synthetic_events();
        backend.drain_deferred_events();
        backend.pump_tick();
        if let Some(accepted) = backend.service_done.remove(&token) {
            result = accepted;
            done = true;
            break;
        }
        if backend.quitting || backend.dropping {
            break;
        }
        let mut event = HaikuEvent::default();
        let got = unsafe { rsf_haiku_wait_event(&mut event, 0) };
        if got == 1 {
            handle_dialog_event(backend, event);
            if let Some(accepted) = backend.service_done.remove(&token) {
                result = accepted;
                done = true;
                break;
            }
            continue;
        }
        let got = unsafe { rsf_haiku_wait_event(&mut event, 20) };
        if got == 1 {
            handle_dialog_event(backend, event);
            if let Some(accepted) = backend.service_done.remove(&token) {
                result = accepted;
                done = true;
            }
        }
    }
    done && result
}

pub(super) fn msgbox(
    backend: &mut HaikuBackend,
    kind: MsgBoxKind,
    title: &str,
    msg: &str,
) {
    if is_snapshot(backend) {
        eprintln!("rsfusion: snapshot: message box skipped");
        return;
    }
    let parent = current_top_window(backend);
    let kind_code = match kind {
        MsgBoxKind::Info => 0,
        MsgBoxKind::Warning => 1,
        MsgBoxKind::Error => 2,
    };
    let c_title = support::cstring(title);
    let c_msg = support::cstring(msg);
    let token = unsafe {
        rsf_haiku_alert_begin(parent, c_title.as_ptr(), c_msg.as_ptr(), kind_code, 0)
    };
    if token != 0 {
        wait_for_token(backend, token);
    }
}

pub(super) fn confirm(backend: &mut HaikuBackend, title: &str, msg: &str) -> bool {
    if is_snapshot(backend) {
        eprintln!("rsfusion: snapshot: confirm dialog skipped");
        return false;
    }
    let parent = current_top_window(backend);
    let c_title = support::cstring(title);
    let c_msg = support::cstring(msg);
    let token = unsafe {
        rsf_haiku_alert_begin(parent, c_title.as_ptr(), c_msg.as_ptr(), 1, 1)
    };
    if token == 0 {
        return false;
    }
    wait_for_token(backend, token)
}

fn run_file_dialog(
    backend: &mut HaikuBackend,
    title: &str,
    filter: &str,
    mode: i32,
) -> Option<PathBuf> {
    let parent = current_top_window(backend);
    let c_title = support::cstring(title);
    let c_filter = support::cstring(filter);
    let token = unsafe {
        rsf_haiku_file_begin(parent, c_title.as_ptr(), c_filter.as_ptr(), mode)
    };
    if token == 0 {
        return None;
    }
    let accepted = wait_for_token(backend, token);
    let mut buf = vec![0u8; 4096];
    let len = unsafe {
        rsf_haiku_file_finish(
            token,
            buf.as_mut_ptr() as *mut c_char,
            buf.len() as i32,
        )
    };
    unsafe { rsf_haiku_dialog_dispose(token); }
    if !accepted || len <= 0 {
        return None;
    }
    let len = (len as usize).min(buf.len().saturating_sub(1));
    let path = String::from_utf8_lossy(&buf[..len]).into_owned();
    if path.is_empty() {
        None
    } else {
        Some(PathBuf::from(path))
    }
}

pub(super) fn open_file_dialog(
    backend: &mut HaikuBackend,
    title: &str,
    filter: &str,
) -> Option<PathBuf> {
    if is_snapshot(backend) {
        eprintln!("rsfusion: snapshot: open file dialog skipped");
        return None;
    }
    run_file_dialog(backend, title, filter, 0)
}

pub(super) fn save_file_dialog(
    backend: &mut HaikuBackend,
    title: &str,
    filter: &str,
) -> Option<PathBuf> {
    if is_snapshot(backend) {
        eprintln!("rsfusion: snapshot: save file dialog skipped");
        return None;
    }
    run_file_dialog(backend, title, filter, 1)
}

pub(super) fn pick_directory_dialog(backend: &mut HaikuBackend, title: &str) -> Option<PathBuf> {
    if is_snapshot(backend) {
        eprintln!("rsfusion: snapshot: directory dialog skipped");
        return None;
    }
    run_file_dialog(backend, title, "", 2)
}

pub(super) fn set_clipboard_text(text: &str) {
    let c = support::cstring(text);
    unsafe {
        rsf_haiku_clipboard_set_text(c.as_ptr());
    }
}

pub(super) fn get_clipboard_text() -> Option<String> {
    let len = unsafe { rsf_haiku_clipboard_get_text(std::ptr::null_mut(), 0) };
    if len < 0 {
        return None;
    }
    let mut buf = vec![0u8; len as usize + 1];
    let got = unsafe {
        rsf_haiku_clipboard_get_text(buf.as_mut_ptr() as *mut c_char, buf.len() as i32)
    };
    if got < 0 {
        return None;
    }
    let len = (got as usize).min(buf.len().saturating_sub(1));
    Some(String::from_utf8_lossy(&buf[..len]).into_owned())
}

pub(super) fn show_context_menu(
    backend: &mut HaikuBackend,
    items: &[MenuItem],
) -> Option<usize> {
    if is_snapshot(backend) {
        eprintln!("rsfusion: snapshot: context menu skipped");
        return None;
    }
    if items.is_empty() {
        return None;
    }
    unsafe fn add_items(menu: u64, items: &[MenuItem], top_index: Option<usize>) {
        for (idx, item) in items.iter().enumerate() {
            if item.separator {
                rsf_haiku_popup_add_separator(menu);
                continue;
            }
            let current_top = top_index.unwrap_or(idx);
            if !item.children.is_empty() {
                let label = support::cstring(&item.label);
                let submenu = rsf_haiku_popup_menu_create(menu, label.as_ptr());
                if submenu != 0 {
                    add_items(submenu, &item.children, Some(current_top));
                    rsf_haiku_popup_add_submenu(menu, submenu);
                }
                continue;
            }
            let label = support::cstring(&item.label);
            let shortcut = support::cstring(item.shortcut.as_deref().unwrap_or(""));
            let tooltip = support::cstring(item.tooltip.as_deref().unwrap_or(""));
            let checked = item
                .checked
                .map(|value| if value { 1 } else { 0 })
                .unwrap_or(-1);
            let icon = item
                .icon
                .as_deref()
                .filter(|name| !name.is_empty())
                .and_then(crate::icon::icon_bytes);
            let (ptr, len) = match icon {
                Some(bytes) if !bytes.is_empty() => (bytes.as_ptr(), bytes.len() as i32),
                _ => (std::ptr::null(), 0),
            };
            rsf_haiku_popup_add_item(
                menu,
                label.as_ptr(),
                current_top as i32,
                checked,
                shortcut.as_ptr(),
                tooltip.as_ptr(),
                ptr,
                len,
            );
        }
    }
    let window = current_top_window(backend);
    let token = unsafe {
        let menu = rsf_haiku_popup_begin();
        if menu == 0 {
            return None;
        }
        add_items(menu, items, None);
        let token = rsf_haiku_popup_show(menu, window);
        if token == 0 {
            // popup_show deletes the menu when thread creation fails.
            return None;
        }
        token
    };
    let mut done = false;
    while !done && !backend.quitting && !backend.dropping {
        backend.pump_app_messages();
        backend.pump_synthetic_events();
        backend.drain_deferred_events();
        backend.pump_tick_live();
        let mut result = -1i32;
        let ready = unsafe { rsf_haiku_popup_poll(token, &mut result) };
        if ready == 1 {
            done = true;
            break;
        }
        if backend.quitting || backend.dropping {
            break;
        }
        let mut event = HaikuEvent::default();
        let got = unsafe { rsf_haiku_wait_event(&mut event, 0) };
        if got == 1 {
            if event.kind == RSF_EV_KEY_DOWN && event.key == RSF_KEY_ESCAPE {
                break;
            }
            handle_dialog_event(backend, event);
            continue;
        }
        let got = unsafe { rsf_haiku_wait_event(&mut event, 20) };
        if got == 1 {
            if event.kind == RSF_EV_KEY_DOWN && event.key == RSF_KEY_ESCAPE {
                break;
            }
            handle_dialog_event(backend, event);
        }
    }
    if done {
        let mut taken = -1i32;
        let ok = unsafe { rsf_haiku_popup_take(token, &mut taken) };
        if ok == 1 && taken >= 0 {
            Some(taken as usize)
        } else {
            None
        }
    } else {
        unsafe {
            rsf_haiku_popup_dispose(token);
        }
        None
    }
}

pub(super) fn color_dialog(backend: &mut HaikuBackend, initial: Color) -> Option<Color> {
    if is_snapshot(backend) {
        eprintln!("rsfusion: snapshot: colour dialog skipped");
        return None;
    }
    let (r, g, b) = support::color_rgb(initial).unwrap_or((0, 0, 0));
    let parent = current_top_window(backend);
    let token = unsafe { rsf_haiku_color_begin(parent, r as i32, g as i32, b as i32) };
    if token == 0 {
        return None;
    }
    let accepted = wait_for_token(backend, token);
    let (mut out_r, mut out_g, mut out_b) = (0i32, 0i32, 0i32);
    let ok = unsafe {
        rsf_haiku_color_finish(token, &mut out_r, &mut out_g, &mut out_b)
    };
    unsafe { rsf_haiku_dialog_dispose(token); }
    if accepted && ok == 1 {
        Some(support::color_from_rgb(
            out_r.clamp(0, 255) as u8,
            out_g.clamp(0, 255) as u8,
            out_b.clamp(0, 255) as u8,
        ))
    } else {
        None
    }
}

pub(super) fn font_dialog(backend: &mut HaikuBackend, initial: Font) -> Option<Font> {
    if is_snapshot(backend) {
        eprintln!("rsfusion: snapshot: font dialog skipped");
        return None;
    }
    let parent = current_top_window(backend);
    let family = support::cstring(&initial.family);
    let token = unsafe {
        rsf_haiku_font_begin(
            parent,
            family.as_ptr(),
            initial.point_size,
            if initial.bold { 1 } else { 0 },
            if initial.italic { 1 } else { 0 },
            if initial.underline { 1 } else { 0 },
            if initial.strikeout { 1 } else { 0 },
        )
    };
    if token == 0 {
        return None;
    }
    let accepted = wait_for_token(backend, token);
    let mut buf = vec![0u8; 512];
    let (mut size, mut bold, mut italic, mut underline, mut strikeout) =
        (initial.point_size.max(1), 0, 0, 0, 0);
    let ok = unsafe {
        rsf_haiku_font_finish(
            token,
            buf.as_mut_ptr() as *mut c_char,
            buf.len() as i32,
            &mut size,
            &mut bold,
            &mut italic,
            &mut underline,
            &mut strikeout,
        )
    };
    unsafe { rsf_haiku_dialog_dispose(token); }
    if !accepted || ok != 1 {
        return None;
    }
    let nul = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    let out_family = String::from_utf8_lossy(&buf[..nul]).into_owned();
    Some(Font {
        family: if out_family.is_empty() {
            initial.family
        } else {
            out_family
        },
        point_size: size.max(1),
        bold: bold != 0,
        italic: italic != 0,
        underline: underline != 0,
        strikeout: strikeout != 0,
    })
}

pub(super) fn input_text(
    backend: &mut HaikuBackend,
    title: &str,
    label: &str,
    initial: &str,
    password: bool,
) -> Option<String> {
    if is_snapshot(backend) {
        eprintln!("rsfusion: snapshot: text input skipped");
        return None;
    }
    let parent = current_top_window(backend);
    let c_title = support::cstring(title);
    let c_label = support::cstring(label);
    let c_initial = support::cstring(initial);
    let token = unsafe {
        rsf_haiku_input_text_begin(
            parent,
            c_title.as_ptr(),
            c_label.as_ptr(),
            c_initial.as_ptr(),
            if password { 1 } else { 0 },
        )
    };
    if token == 0 {
        return None;
    }
    let accepted = wait_for_token(backend, token);
    let mut buf = vec![0u8; 4096];
    let len = unsafe {
        rsf_haiku_input_text_finish(
            token,
            buf.as_mut_ptr() as *mut c_char,
            buf.len() as i32,
        )
    };
    unsafe { rsf_haiku_dialog_dispose(token); }
    if !accepted || len < 0 {
        return None;
    }
    let len = (len as usize).min(buf.len().saturating_sub(1));
    Some(String::from_utf8_lossy(&buf[..len]).into_owned())
}

pub(super) fn input_int(
    backend: &mut HaikuBackend,
    title: &str,
    label: &str,
    initial: i64,
    min: i64,
    max: i64,
    step: i64,
) -> Option<i64> {
    if is_snapshot(backend) {
        eprintln!("rsfusion: snapshot: integer input skipped");
        return None;
    }
    let parent = current_top_window(backend);
    let c_title = support::cstring(title);
    let c_label = support::cstring(label);
    let token = unsafe {
        rsf_haiku_input_int_begin(
            parent,
            c_title.as_ptr(),
            c_label.as_ptr(),
            initial,
            min,
            max,
            step,
        )
    };
    if token == 0 {
        return None;
    }
    let accepted = wait_for_token(backend, token);
    let mut value = 0i64;
    let ok = unsafe { rsf_haiku_input_int_finish(token, &mut value) };
    unsafe { rsf_haiku_dialog_dispose(token); }
    if accepted && ok == 1 {
        Some(value)
    } else {
        None
    }
}

pub(super) fn input_double(
    backend: &mut HaikuBackend,
    title: &str,
    label: &str,
    initial: f64,
    min: f64,
    max: f64,
    decimals: i32,
) -> Option<f64> {
    if is_snapshot(backend) {
        eprintln!("rsfusion: snapshot: number input skipped");
        return None;
    }
    let parent = current_top_window(backend);
    let c_title = support::cstring(title);
    let c_label = support::cstring(label);
    let token = unsafe {
        rsf_haiku_input_double_begin(
            parent,
            c_title.as_ptr(),
            c_label.as_ptr(),
            initial,
            min,
            max,
            decimals,
        )
    };
    if token == 0 {
        return None;
    }
    let accepted = wait_for_token(backend, token);
    let mut value = 0.0f64;
    let ok = unsafe { rsf_haiku_input_double_finish(token, &mut value) };
    unsafe { rsf_haiku_dialog_dispose(token); }
    if accepted && ok == 1 {
        Some(value)
    } else {
        None
    }
}

pub(super) fn input_item(
    backend: &mut HaikuBackend,
    title: &str,
    label: &str,
    items: &[String],
    current: usize,
    editable: bool,
) -> Option<usize> {
    if is_snapshot(backend) {
        eprintln!("rsfusion: snapshot: item input skipped");
        return None;
    }
    let parent = current_top_window(backend);
    let c_title = support::cstring(title);
    let c_label = support::cstring(label);
    let (text_buf, spans) = support::encode_spans(items);
    let token = unsafe {
        rsf_haiku_input_item_begin(
            parent,
            c_title.as_ptr(),
            c_label.as_ptr(),
            text_buf.as_ptr() as *const c_char,
            text_buf.len() as i32,
            spans.as_ptr(),
            items.len() as i32,
            current as i32,
            if editable { 1 } else { 0 },
        )
    };
    if token == 0 {
        return None;
    }
    let accepted = wait_for_token(backend, token);
    let mut index = -1i32;
    let ok = unsafe { rsf_haiku_input_item_finish(token, &mut index) };
    unsafe { rsf_haiku_dialog_dispose(token); }
    if accepted && ok == 1 && index >= 0 && (index as usize) < items.len() {
        Some(index as usize)
    } else {
        None
    }
}

pub(super) fn progress_dialog_open(
    backend: &mut HaikuBackend,
    title: &str,
    label: &str,
    min: i64,
    max: i64,
    cancelable: bool,
) -> u64 {
    if is_snapshot(backend) {
        eprintln!("rsfusion: snapshot: progress dialog skipped");
        return 0;
    }
    let parent = current_top_window(backend);
    let c_title = support::cstring(title);
    let c_label = support::cstring(label);
    let token = unsafe {
        rsf_haiku_progress_open(
            parent,
            c_title.as_ptr(),
            c_label.as_ptr(),
            min,
            max,
            if cancelable { 1 } else { 0 },
        )
    };
    if token == 0 {
        return 0;
    }
    let id = backend.next_progress_id.max(1);
    backend.next_progress_id = id.wrapping_add(1).max(1);
    backend.progress_windows.insert(id, token);
    id
}

pub(super) fn progress_dialog_set_value(
    backend: &mut HaikuBackend,
    id: u64,
    value: i64,
    label: &str,
) {
    if id == 0 {
        return;
    }
    let Some(&token) = backend.progress_windows.get(&id) else {
        return;
    };
    let c_label = support::cstring(label);
    unsafe {
        rsf_haiku_progress_set(token, value, c_label.as_ptr());
    }
    backend.pump_nested_nonblocking();
}

pub(super) fn progress_dialog_cancelled(backend: &HaikuBackend, id: u64) -> bool {
    if id == 0 {
        return false;
    }
    let Some(&token) = backend.progress_windows.get(&id) else {
        return false;
    };
    unsafe { rsf_haiku_progress_cancelled(token) != 0 }
}

pub(super) fn progress_dialog_close(backend: &mut HaikuBackend, id: u64) -> bool {
    if id == 0 {
        return false;
    }
    let Some(token) = backend.progress_windows.remove(&id) else {
        return false;
    };
    unsafe { rsf_haiku_progress_close(token) != 0 }
}
