//! Native dialog/chrome-adjacent services for the GTK3 port.
//!
//! All blocking native dialogs are parented to the current top window (main
//! window or innermost modal dialog) and return immediately in snapshot mode
//! with a diagnostic, matching the AppKit port. Their blocking loops pump the
//! backend's Tick/event queue so worker-thread wakes are handled (and mpsc
//! messages are delivered when the active view state is not borrowed by an
//! outer callback); the progress dialog is modal to its parent and cleans its
//! table entry from GTK's destroy signal.

use super::chrome;
use super::ffi::*;
use super::support;
use super::Gtk3Backend;
use crate::menu::MenuItem;
use crate::ports::MsgBoxKind;
use crate::types::{Color, Font};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::os::raw::{c_char, c_int};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const PANGO_SCALE: i32 = 1024;

unsafe fn configure_modal(dialog: *mut GtkWidget, parent: *mut GtkWidget) {
    if dialog.is_null() {
        return;
    }
    gtk_window_set_modal(dialog, 1);
    gtk_window_set_destroy_with_parent(dialog, 1);
    if !parent.is_null() {
        gtk_window_set_transient_for(dialog, parent);
    }
}

// ---- Nested-loop dialog runner ---------------------------------------------

#[derive(Default)]
struct DialogResponseState {
    response: Option<c_int>,
}

struct DialogResponseCtx {
    state: *mut DialogResponseState,
}

unsafe extern "C" fn drop_dialog_ctx(data: *mut c_void, _closure: *mut c_void) {
    crate::panic_guard::guard(|| {
        if !data.is_null() {
            drop(Box::from_raw(data as *mut DialogResponseCtx));
        }
    });
}

unsafe extern "C" fn on_dialog_response(
    _dialog: *mut GtkWidget,
    response: c_int,
    data: *mut c_void,
) {
    crate::panic_guard::guard(|| {
        if data.is_null() {
            return;
        }
        let ctx = &*(data as *const DialogResponseCtx);
        if !ctx.state.is_null() {
            (*ctx.state).response = Some(response);
        }
    });
}

unsafe extern "C" fn on_dialog_delete_event(
    dialog: *mut GtkWidget,
    _event: *mut c_void,
    _data: *mut c_void,
) -> c_int {
    crate::panic_guard::guard(|| -> c_int {
        if !dialog.is_null() {
            gtk_dialog_response(dialog, GTK_RESPONSE_DELETE_EVENT);
        }
        1
    })
    .unwrap_or(1)
}

/// Owns one native dialog while it runs on our backend-pumping nested loop.
/// The response state is heap-owned and outlives the GTK signal closures: the
/// dialog is destroyed before the state box is released.
struct DialogSession {
    dialog: *mut GtkWidget,
    state: *mut DialogResponseState,
}

impl DialogSession {
    unsafe fn new(dialog: *mut GtkWidget) -> Self {
        let state = Box::into_raw(Box::new(DialogResponseState::default()));
        let ctx = Box::into_raw(Box::new(DialogResponseCtx { state }));
        let cb: GCallback = std::mem::transmute::<
            unsafe extern "C" fn(*mut GtkWidget, c_int, *mut c_void),
            GCallback,
        >(on_dialog_response);
        g_signal_connect_data(
            dialog as *mut c_void,
            b"response\0".as_ptr() as *const c_char,
            cb,
            ctx as *mut c_void,
            Some(drop_dialog_ctx),
            G_CONNECT_DEFAULT,
        );
        let cb: GCallback = std::mem::transmute::<
            unsafe extern "C" fn(*mut GtkWidget, *mut c_void, *mut c_void) -> c_int,
            GCallback,
        >(on_dialog_delete_event);
        g_signal_connect_data(
            dialog as *mut c_void,
            b"delete-event\0".as_ptr() as *const c_char,
            cb,
            std::ptr::null_mut(),
            None,
            G_CONNECT_DEFAULT,
        );
        Self { dialog, state }
    }

    unsafe fn show_all(&self) {
        if !self.dialog.is_null() {
            gtk_widget_show_all(self.dialog);
        }
    }

    unsafe fn run(&mut self, backend: &mut Gtk3Backend) -> c_int {
        while (*self.state).response.is_none() && !backend.quitting {
            backend.pump_tick();
            if (*self.state).response.is_some() || backend.quitting {
                break;
            }
            g_main_context_iteration(std::ptr::null_mut(), 1);
            backend.pump_tick();
        }
        (*self.state).response.unwrap_or(GTK_RESPONSE_DELETE_EVENT)
    }
}

impl Drop for DialogSession {
    fn drop(&mut self) {
        unsafe {
            if !self.dialog.is_null() {
                gtk_widget_destroy(self.dialog);
                self.dialog = std::ptr::null_mut();
            }
            if !self.state.is_null() {
                drop(Box::from_raw(self.state));
                self.state = std::ptr::null_mut();
            }
        }
    }
}

pub(super) fn msgbox(
    backend: &mut Gtk3Backend,
    kind: MsgBoxKind,
    title: &str,
    msg: &str,
) {
    if backend.snapshot_path.is_some() {
        eprintln!("rsfusion: snapshot: message box skipped");
        return;
    }
    let parent = backend.current_top_window();
    unsafe {
        let kind_id: c_int = match kind {
            MsgBoxKind::Info => 0,
            MsgBoxKind::Warning => 1,
            MsgBoxKind::Error => 2,
        };
        let t = support::cstring(title);
        let m = support::cstring(msg);
        let dialog = rsf_gtk_message_dialog_new(parent, kind_id, 0, t.as_ptr(), m.as_ptr());
        if dialog.is_null() {
            return;
        }
        configure_modal(dialog, parent);
        let mut session = DialogSession::new(dialog);
        session.show_all();
        let _ = session.run(backend);
    }
}

pub(super) fn confirm(backend: &mut Gtk3Backend, title: &str, msg: &str) -> bool {
    if backend.snapshot_path.is_some() {
        eprintln!("rsfusion: snapshot: confirm dialog skipped");
        return false;
    }
    let parent = backend.current_top_window();
    unsafe {
        let t = support::cstring(title);
        let m = support::cstring(msg);
        let dialog = rsf_gtk_message_dialog_new(parent, 3, 1, t.as_ptr(), m.as_ptr());
        if dialog.is_null() {
            return false;
        }
        configure_modal(dialog, parent);
        let mut session = DialogSession::new(dialog);
        session.show_all();
        let response = session.run(backend);
        response == GTK_RESPONSE_YES
    }
}

/// Extract filter groups from Qt-style (`"Images (*.png *.jpg);;Text
/// (*.txt)"`) or bare glob filters. Each group is `(display name, patterns)`.
pub(super) fn parse_filter_groups(filter: &str) -> Vec<(String, Vec<String>)> {
    let mut groups = Vec::new();
    for part in filter.split(";;") {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let (name, pattern_text) = match (part.find('('), part.rfind(')')) {
            (Some(a), Some(b)) if b > a => {
                (part[..a].trim().to_string(), part[a + 1..b].trim())
            }
            _ => (String::new(), part),
        };
        let mut patterns: Vec<String> = Vec::new();
        for token in pattern_text.split(|c: char| c.is_whitespace() || c == ',' || c == ';') {
            let token = token.trim_matches(|c: char| {
                matches!(c, '(' | ')' | '"' | '\'' | ',')
            });
            if token.is_empty() {
                continue;
            }
            let pattern = if token == "*"
                || token.contains('*')
                || token.contains('?')
            {
                token.to_string()
            } else if let Some(ext) = token.strip_prefix('.') {
                format!("*.{}", ext)
            } else if token
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                && !token.eq_ignore_ascii_case("all")
                && !token.eq_ignore_ascii_case("files")
            {
                format!("*.{}", token)
            } else {
                continue;
            };
            if !patterns.contains(&pattern) {
                patterns.push(pattern);
            }
        }
        if patterns.is_empty() {
            if part.eq_ignore_ascii_case("all files")
                || name.eq_ignore_ascii_case("all files")
            {
                patterns.push("*".to_string());
            } else {
                continue;
            }
        }
        let display = if name.is_empty() {
            patterns.join(" ")
        } else {
            name
        };
        groups.push((display, patterns));
    }
    groups
}

unsafe fn apply_file_filters(chooser: *mut GtkWidget, filter: &str) {
    for (name, patterns) in parse_filter_groups(filter) {
        let file_filter = gtk_file_filter_new();
        if file_filter.is_null() {
            continue;
        }
        let c_name = support::cstring(&name);
        gtk_file_filter_set_name(file_filter, c_name.as_ptr());
        for pattern in patterns {
            let c_pattern = support::cstring(&pattern);
            gtk_file_filter_add_pattern(file_filter, c_pattern.as_ptr());
        }
        gtk_file_chooser_add_filter(chooser, file_filter);
    }
}

unsafe fn run_file_dialog(
    backend: &mut Gtk3Backend,
    parent: *mut GtkWidget,
    title: &str,
    filter: &str,
    action: c_int,
) -> Option<PathBuf> {
    let c_title = support::cstring(title);
    let dialog = rsf_gtk_file_chooser_dialog_new(c_title.as_ptr(), parent, action);
    if dialog.is_null() {
        return None;
    }
    configure_modal(dialog, parent);
    apply_file_filters(dialog, filter);
    let mut session = DialogSession::new(dialog);
    session.show_all();
    let response = session.run(backend);
    let result = if response == GTK_RESPONSE_ACCEPT || response == GTK_RESPONSE_OK {
        let ptr = gtk_file_chooser_get_filename(dialog);
        if ptr.is_null() {
            None
        } else {
            let value = support::cstr_to_string(ptr);
            g_free(ptr as *mut c_void);
            if value.is_empty() {
                None
            } else {
                Some(PathBuf::from(value))
            }
        }
    } else {
        None
    };
    drop(session);
    result
}

pub(super) fn open_file_dialog(
    backend: &mut Gtk3Backend,
    title: &str,
    filter: &str,
) -> Option<PathBuf> {
    if backend.snapshot_path.is_some() {
        eprintln!("rsfusion: snapshot: open file dialog skipped");
        return None;
    }
    let parent = backend.current_top_window();
    unsafe { run_file_dialog(backend, parent, title, filter, GTK_FILE_CHOOSER_ACTION_OPEN) }
}

pub(super) fn save_file_dialog(
    backend: &mut Gtk3Backend,
    title: &str,
    filter: &str,
) -> Option<PathBuf> {
    if backend.snapshot_path.is_some() {
        eprintln!("rsfusion: snapshot: save file dialog skipped");
        return None;
    }
    let parent = backend.current_top_window();
    unsafe { run_file_dialog(backend, parent, title, filter, GTK_FILE_CHOOSER_ACTION_SAVE) }
}

pub(super) fn pick_directory_dialog(
    backend: &mut Gtk3Backend,
    title: &str,
) -> Option<PathBuf> {
    if backend.snapshot_path.is_some() {
        eprintln!("rsfusion: snapshot: directory dialog skipped");
        return None;
    }
    let parent = backend.current_top_window();
    unsafe {
        run_file_dialog(
            backend,
            parent,
            title,
            "",
            GTK_FILE_CHOOSER_ACTION_SELECT_FOLDER,
        )
    }
}

pub(super) fn set_clipboard_text(text: &str) {
    unsafe {
        let c = support::cstring(text);
        rsf_gtk_clipboard_set_text(c.as_ptr());
    }
}

type ClipboardResult = Arc<Mutex<Option<Option<String>>>>;

unsafe extern "C" fn on_clipboard_text(text: *const c_char, data: *mut c_void) {
    crate::panic_guard::guard(|| {
        if data.is_null() {
            return;
        }
        let result = Arc::from_raw(data as *const Mutex<Option<Option<String>>>);
        let value = if text.is_null() {
            None
        } else {
            Some(support::cstr_to_string(text))
        };
        if let Ok(mut guard) = result.lock() {
            *guard = Some(value);
        };
    });
}

pub(super) fn get_clipboard_text(backend: &mut Gtk3Backend) -> Option<String> {
    let result: ClipboardResult = Arc::new(Mutex::new(None));
    let raw = Arc::into_raw(Arc::clone(&result));
    unsafe {
        rsf_gtk_clipboard_request_text(on_clipboard_text, raw as *mut c_void);
    }
    let started = Instant::now();
    loop {
        let done = result.lock().map(|g| g.is_some()).unwrap_or(true);
        if done || backend.quitting || started.elapsed() > Duration::from_secs(5) {
            break;
        }
        backend.pump_tick();
        let done = result.lock().map(|g| g.is_some()).unwrap_or(true);
        if done || backend.quitting {
            break;
        }
        unsafe {
            g_main_context_iteration(std::ptr::null_mut(), 1);
        }
        backend.pump_tick();
    }
    let out = result.lock().ok().and_then(|mut guard| guard.take()).flatten();
    out
}

// ---- Context menu -----------------------------------------------------------

struct ContextMenuCtx {
    state: *mut chrome::MenuPickState,
}

unsafe extern "C" fn drop_context_ctx(data: *mut c_void, _closure: *mut c_void) {
    crate::panic_guard::guard(|| {
        if !data.is_null() {
            drop(Box::from_raw(data as *mut ContextMenuCtx));
        }
    });
}

unsafe extern "C" fn on_context_deactivate(_menu: *mut GtkWidget, data: *mut c_void) {
    crate::panic_guard::guard(|| {
        if data.is_null() {
            return;
        }
        let ctx = &*(data as *const ContextMenuCtx);
        if !ctx.state.is_null() {
            (*ctx.state).done = true;
        }
    });
}

pub(super) fn show_context_menu(
    backend: &mut Gtk3Backend,
    items: &[MenuItem],
) -> Option<usize> {
    if backend.snapshot_path.is_some() {
        eprintln!("rsfusion: snapshot: context menu skipped");
        return None;
    }
    if items.is_empty() {
        return None;
    }
    let parent = backend.current_top_window();
    unsafe {
        // Heap-own the selection state so a menu destroyed asynchronously (WM
        // change, teardown) can never write into a dead stack frame. The popup
        // loop pumps Tick so worker mpsc messages still arrive while open.
        let mut state = Box::new(chrome::MenuPickState {
            chosen: None,
            done: false,
        });
        let state_ptr: *mut chrome::MenuPickState = &mut *state;
        let menu = chrome::build_context_menu(items, state_ptr);
        if menu.is_null() {
            return None;
        }
        if !parent.is_null() {
            gtk_menu_attach_to_widget(menu, parent, None);
        }
        let ctx = Box::into_raw(Box::new(ContextMenuCtx { state: state_ptr }));
        let cb: GCallback = std::mem::transmute::<
            unsafe extern "C" fn(*mut GtkWidget, *mut c_void),
            GCallback,
        >(on_context_deactivate);
        g_signal_connect_data(
            menu as *mut c_void,
            b"deactivate\0".as_ptr() as *const c_char,
            cb,
            ctx as *mut c_void,
            Some(drop_context_ctx),
            G_CONNECT_DEFAULT,
        );
        rsf_gtk_menu_popup_pointer(menu);
        while !state.done && !backend.quitting {
            backend.pump_tick_live();
            if state.done || backend.quitting {
                break;
            }
            g_main_context_iteration(std::ptr::null_mut(), 1);
            backend.pump_tick_live();
        }
        let chosen = state.chosen;
        gtk_widget_destroy(menu);
        drop(state);
        chosen
    }
}

fn to_rgba(color: Color) -> GdkRGBA {
    let (r, g, b) = match color {
        Color::Inherit | Color::Black => (0, 0, 0),
        Color::White => (255, 255, 255),
        Color::Red => (255, 0, 0),
        Color::Green => (0, 255, 0),
        Color::Blue => (0, 0, 255),
        Color::Custom(r, g, b) => (r, g, b),
    };
    GdkRGBA {
        red: r as f64 / 255.0,
        green: g as f64 / 255.0,
        blue: b as f64 / 255.0,
        alpha: 1.0,
    }
}

fn from_rgba(rgba: &GdkRGBA) -> Color {
    let component = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    match (
        component(rgba.red),
        component(rgba.green),
        component(rgba.blue),
    ) {
        (0, 0, 0) => Color::Black,
        (255, 255, 255) => Color::White,
        (255, 0, 0) => Color::Red,
        (0, 255, 0) => Color::Green,
        (0, 0, 255) => Color::Blue,
        (r, g, b) => Color::Custom(r, g, b),
    }
}

pub(super) fn color_dialog(
    backend: &mut Gtk3Backend,
    initial: Color,
) -> Option<Color> {
    if backend.snapshot_path.is_some() {
        eprintln!("rsfusion: snapshot: colour dialog skipped");
        return None;
    }
    let parent = backend.current_top_window();
    unsafe {
        let title = support::cstring("Select Color");
        let dialog = gtk_color_chooser_dialog_new(title.as_ptr(), parent);
        if dialog.is_null() {
            return None;
        }
        configure_modal(dialog, parent);
        gtk_color_chooser_set_use_alpha(dialog, 0);
        let seed = to_rgba(initial);
        gtk_color_chooser_set_rgba(dialog, &seed);
        gtk_dialog_set_default_response(dialog, GTK_RESPONSE_OK);
        rsf_gtk_dialog_bind_keys(dialog, GTK_RESPONSE_CANCEL, GTK_RESPONSE_OK);
        let mut session = DialogSession::new(dialog);
        session.show_all();
        let response = session.run(backend);
        let chosen = if response == GTK_RESPONSE_OK || response == GTK_RESPONSE_ACCEPT {
            let mut rgba = GdkRGBA::default();
            gtk_color_chooser_get_rgba(dialog, &mut rgba);
            Some(from_rgba(&rgba))
        } else {
            None
        };
        drop(session);
        chosen
    }
}

unsafe fn available_font_families() -> Vec<String> {
    let mut families_ptr: *mut *mut PangoFontFamily = std::ptr::null_mut();
    let mut count: c_int = 0;
    let map = pango_cairo_font_map_get_default();
    if map.is_null() {
        return Vec::new();
    }
    pango_font_map_list_families(map, &mut families_ptr, &mut count);
    if families_ptr.is_null() || count <= 0 {
        return Vec::new();
    }
    let slice = std::slice::from_raw_parts(families_ptr, count as usize);
    let mut out = Vec::with_capacity(slice.len());
    for &family in slice {
        let name = pango_font_family_get_name(family);
        if !name.is_null() {
            out.push(support::cstr_to_string(name));
        }
    }
    g_free(families_ptr as *mut c_void);
    out
}

unsafe fn resolve_font_family(wanted: &str) -> String {
    let families = available_font_families();
    let wanted = wanted.trim();
    let generic = |name: &str| {
        let lower = name.to_ascii_lowercase();
        lower.is_empty()
            || matches!(
                lower.as_str(),
                "sans" | "sans serif" | "sans-serif" | "system-ui" | "system ui"
                    | "default" | "ui" | "monospace"
            )
    };
    if !wanted.is_empty() && !generic(wanted) {
        if let Some(found) = families
            .iter()
            .find(|family| family.eq_ignore_ascii_case(wanted))
        {
            return found.clone();
        }
    }
    let theme = crate::theme::cached_shared();
    let fallback = if wanted.eq_ignore_ascii_case("monospace") {
        theme.monospace_font.family.clone()
    } else {
        theme.ui_font.family.clone()
    };
    if let Some(found) = families
        .iter()
        .find(|family| family.eq_ignore_ascii_case(&fallback))
    {
        return found.clone();
    }
    families
        .first()
        .cloned()
        .unwrap_or_else(|| if wanted.is_empty() { "Sans".to_string() } else { wanted.to_string() })
}

pub(super) fn font_dialog(
    backend: &mut Gtk3Backend,
    initial: Font,
) -> Option<Font> {
    if backend.snapshot_path.is_some() {
        eprintln!("rsfusion: snapshot: font dialog skipped");
        return None;
    }
    let parent = backend.current_top_window();
    unsafe {
        let title = support::cstring("Select Font");
        let dialog = gtk_font_chooser_dialog_new(title.as_ptr(), parent);
        if dialog.is_null() {
            return None;
        }
        configure_modal(dialog, parent);
        let family = resolve_font_family(&initial.family);
        let desc = pango_font_description_new();
        if !desc.is_null() {
            if !family.is_empty() {
                let c_family = support::cstring(&family);
                pango_font_description_set_family(desc, c_family.as_ptr());
            }
            let points = if initial.point_size > 0 {
                initial.point_size
            } else {
                12
            };
            pango_font_description_set_size(desc, points.saturating_mul(PANGO_SCALE));
            pango_font_description_set_weight(desc, if initial.bold { 700 } else { 400 });
            pango_font_description_set_style(desc, if initial.italic { 2 } else { 0 });
            gtk_font_chooser_set_font_desc(dialog, desc);
            pango_font_description_free(desc);
        }
        gtk_dialog_set_default_response(dialog, GTK_RESPONSE_OK);
        rsf_gtk_dialog_bind_keys(dialog, GTK_RESPONSE_CANCEL, GTK_RESPONSE_OK);
        let mut session = DialogSession::new(dialog);
        session.show_all();
        let response = session.run(backend);
        let chosen = if response == GTK_RESPONSE_OK || response == GTK_RESPONSE_ACCEPT {
            let mut result = initial.clone();
            let selected = gtk_font_chooser_get_font_desc(dialog);
            if !selected.is_null() {
                let family_ptr = pango_font_description_get_family(selected);
                if !family_ptr.is_null() {
                    let family = support::cstr_to_string(family_ptr);
                    if !family.is_empty() {
                        result.family = family;
                    }
                }
                let size = pango_font_description_get_size(selected);
                if size > 0 {
                    let points = (size + PANGO_SCALE / 2) / PANGO_SCALE;
                    if points > 0 {
                        result.point_size = points;
                    }
                }
                let weight = pango_font_description_get_weight(selected);
                result.bold = weight >= 600;
                let style = pango_font_description_get_style(selected);
                result.italic = style != 0;
                pango_font_description_free(selected);
            }
            // GtkFontChooser does not edit underline/strikeout; preserve the
            // caller's initial values for those attributes.
            Some(result)
        } else {
            None
        };
        drop(session);
        chosen
    }
}

unsafe fn input_dialog_base(parent: *mut GtkWidget, title: &str) -> (*mut GtkWidget, *mut GtkWidget) {
    let dialog = gtk_dialog_new();
    if dialog.is_null() {
        return (std::ptr::null_mut(), std::ptr::null_mut());
    }
    let c_title = support::cstring(title);
    gtk_window_set_title(dialog, c_title.as_ptr());
    configure_modal(dialog, parent);
    let cancel = support::cstring("_Cancel");
    gtk_dialog_add_button(dialog, cancel.as_ptr(), GTK_RESPONSE_CANCEL);
    let ok = support::cstring("_OK");
    gtk_dialog_add_button(dialog, ok.as_ptr(), GTK_RESPONSE_OK);
    gtk_dialog_set_default_response(dialog, GTK_RESPONSE_OK);
    rsf_gtk_dialog_bind_keys(dialog, GTK_RESPONSE_CANCEL, GTK_RESPONSE_OK);
    let content = gtk_dialog_get_content_area(dialog);
    gtk_container_set_border_width(content, 10);
    gtk_box_set_spacing(content, 8);
    (dialog, content)
}

unsafe fn add_input_label(content: *mut GtkWidget, label: &str) {
    if label.is_empty() {
        return;
    }
    let c = support::cstring(label);
    let label_widget = gtk_label_new(c.as_ptr());
    gtk_label_set_xalign(label_widget, 0.0);
    gtk_box_pack_start(content, label_widget, 0, 1, 0);
}

unsafe fn begin_input_dialog(dialog: *mut GtkWidget) -> DialogSession {
    let session = DialogSession::new(dialog);
    session.show_all();
    session
}

fn input_accepted(response: c_int) -> bool {
    response == GTK_RESPONSE_OK || response == GTK_RESPONSE_ACCEPT
}

pub(super) fn input_text(
    backend: &mut Gtk3Backend,
    title: &str,
    label: &str,
    initial: &str,
    password: bool,
) -> Option<String> {
    if backend.snapshot_path.is_some() {
        eprintln!("rsfusion: snapshot: text input skipped");
        return None;
    }
    let parent = backend.current_top_window();
    unsafe {
        let (dialog, content) = input_dialog_base(parent, title);
        if dialog.is_null() {
            return None;
        }
        add_input_label(content, label);
        let entry = gtk_entry_new();
        gtk_entry_set_width_chars(entry, 24);
        let c_initial = support::cstring(initial);
        gtk_entry_set_text(entry, c_initial.as_ptr());
        gtk_entry_set_visibility(entry, if password { 0 } else { 1 });
        gtk_entry_set_activates_default(entry, 1);
        gtk_box_pack_start(content, entry, 0, 1, 0);
        gtk_widget_grab_focus(entry);
        let mut session = begin_input_dialog(dialog);
        let accepted = input_accepted(session.run(backend));
        let result = if accepted {
            Some(support::cstr_to_string(gtk_entry_get_text(entry)))
        } else {
            None
        };
        drop(session);
        result
    }
}

pub(super) fn input_int(
    backend: &mut Gtk3Backend,
    title: &str,
    label: &str,
    initial: i64,
    min: i64,
    max: i64,
    step: i64,
) -> Option<i64> {
    if backend.snapshot_path.is_some() {
        eprintln!("rsfusion: snapshot: integer input skipped");
        return None;
    }
    let parent = backend.current_top_window();
    unsafe {
        let (dialog, content) = input_dialog_base(parent, title);
        if dialog.is_null() {
            return None;
        }
        add_input_label(content, label);
        let (lo, hi) = if min <= max { (min, max) } else { (min, min) };
        let step_f = if step > 0 { step as f64 } else { 1.0 };
        let spin = gtk_spin_button_new_with_range(lo as f64, hi as f64, step_f);
        gtk_spin_button_set_digits(spin, 0);
        gtk_spin_button_set_numeric(spin, 1);
        gtk_spin_button_set_increments(spin, step_f, step_f * 10.0);
        let clamped_initial = initial.clamp(lo, hi);
        gtk_spin_button_set_value(spin, clamped_initial as f64);
        gtk_entry_set_activates_default(spin, 1);
        gtk_box_pack_start(content, spin, 0, 1, 0);
        gtk_widget_grab_focus(spin);
        let mut session = begin_input_dialog(dialog);
        let accepted = input_accepted(session.run(backend));
        let result = if accepted {
            gtk_spin_button_update(spin);
            let raw = gtk_spin_button_get_value(spin);
            let value = if raw.is_finite() {
                raw.round() as i64
            } else {
                initial
            };
            let value = if min <= max {
                value.clamp(min, max)
            } else {
                value
            };
            Some(value)
        } else {
            None
        };
        drop(session);
        result
    }
}

pub(super) fn input_double(
    backend: &mut Gtk3Backend,
    title: &str,
    label: &str,
    initial: f64,
    min: f64,
    max: f64,
    decimals: i32,
) -> Option<f64> {
    if backend.snapshot_path.is_some() {
        eprintln!("rsfusion: snapshot: number input skipped");
        return None;
    }
    let parent = backend.current_top_window();
    unsafe {
        let (dialog, content) = input_dialog_base(parent, title);
        if dialog.is_null() {
            return None;
        }
        add_input_label(content, label);
        let lo = if min.is_finite() { min } else { -1.0e9 };
        let hi = if max.is_finite() {
            max
        } else {
            1.0e9
        };
        let (lo, hi) = if lo <= hi { (lo, hi) } else { (hi, lo) };
        let spin = gtk_spin_button_new_with_range(lo, hi, 1.0);
        let digits = decimals.clamp(0, 10);
        gtk_spin_button_set_digits(spin, digits);
        gtk_spin_button_set_numeric(spin, 1);
        gtk_spin_button_set_increments(spin, 1.0, 10.0);
        let init = if initial.is_finite() {
            initial.clamp(lo, hi)
        } else {
            lo
        };
        gtk_spin_button_set_value(spin, init);
        gtk_entry_set_activates_default(spin, 1);
        gtk_box_pack_start(content, spin, 0, 1, 0);
        gtk_widget_grab_focus(spin);
        let mut session = begin_input_dialog(dialog);
        let accepted = input_accepted(session.run(backend));
        let result = if accepted {
            gtk_spin_button_update(spin);
            let raw = gtk_spin_button_get_value(spin);
            let value = if raw.is_finite() {
                if min.is_finite() && max.is_finite() && min <= max {
                    raw.clamp(min, max)
                } else {
                    raw
                }
            } else {
                initial
            };
            Some(value)
        } else {
            None
        };
        drop(session);
        result
    }
}

pub(super) fn input_item(
    backend: &mut Gtk3Backend,
    title: &str,
    label: &str,
    items: &[String],
    current: usize,
    editable: bool,
) -> Option<usize> {
    if backend.snapshot_path.is_some() {
        eprintln!("rsfusion: snapshot: item input skipped");
        return None;
    }
    let parent = backend.current_top_window();
    unsafe {
        let (dialog, content) = input_dialog_base(parent, title);
        if dialog.is_null() {
            return None;
        }
        add_input_label(content, label);
        let combo = if editable {
            gtk_combo_box_text_new_with_entry()
        } else {
            gtk_combo_box_text_new()
        };
        for item in items {
            let c = support::cstring(item);
            gtk_combo_box_text_append_text(combo, c.as_ptr());
        }
        if current < items.len() {
            gtk_combo_box_set_active(combo, current as c_int);
        }
        let entry = if editable {
            let child = gtk_bin_get_child(combo);
            if !child.is_null() {
                if let Some(text) = items.get(current) {
                    let c = support::cstring(text);
                    gtk_entry_set_text(child, c.as_ptr());
                }
                gtk_entry_set_activates_default(child, 1);
                gtk_widget_grab_focus(child);
            } else {
                gtk_widget_grab_focus(combo);
            }
            child
        } else {
            gtk_widget_grab_focus(combo);
            std::ptr::null_mut()
        };
        gtk_box_pack_start(content, combo, 0, 1, 0);
        let mut session = begin_input_dialog(dialog);
        let accepted = input_accepted(session.run(backend));
        let result = if accepted {
            if editable && !entry.is_null() {
                let chosen = support::cstr_to_string(gtk_entry_get_text(entry));
                match items.iter().position(|item| item == &chosen) {
                    Some(index) => Some(index),
                    None => Some(current),
                }
            } else {
                let active = gtk_combo_box_get_active(combo);
                if active >= 0 && (active as usize) < items.len() {
                    Some(active as usize)
                } else {
                    None
                }
            }
        } else {
            None
        };
        drop(session);
        result
    }
}

// ---- Modeless progress dialog ------------------------------------------------

struct ProgressEntry {
    dialog: *mut GtkWidget,
    label: *mut GtkWidget,
    bar: *mut GtkWidget,
    min: i64,
    max: i64,
    cancelled: bool,
}

thread_local! {
    static PROGRESS: RefCell<HashMap<u64, ProgressEntry>> = RefCell::new(HashMap::new());
    static NEXT_PROGRESS_ID: Cell<u64> = const { Cell::new(1) };
}

#[derive(Clone, Copy)]
struct ProgressSignalCtx {
    id: u64,
}

unsafe extern "C" fn drop_progress_ctx(data: *mut c_void, _closure: *mut c_void) {
    crate::panic_guard::guard(|| {
        if !data.is_null() {
            drop(Box::from_raw(data as *mut ProgressSignalCtx));
        }
    });
}

unsafe extern "C" fn on_progress_response(
    _dialog: *mut GtkWidget,
    response: c_int,
    data: *mut c_void,
) {
    crate::panic_guard::guard(|| {
        if data.is_null() {
            return;
        }
        let ctx = &*(data as *const ProgressSignalCtx);
        if response != GTK_RESPONSE_CANCEL && response != GTK_RESPONSE_DELETE_EVENT {
            return;
        }
        let dialog = PROGRESS.with(|table| {
            table.borrow_mut().get_mut(&ctx.id).map(|entry| {
                entry.cancelled = true;
                entry.dialog
            })
        });
        if let Some(dialog) = dialog {
            if !dialog.is_null() {
                gtk_widget_hide(dialog);
            }
        }
    });
}

unsafe extern "C" fn on_progress_delete_event(
    _dialog: *mut GtkWidget,
    _event: *mut c_void,
    data: *mut c_void,
) -> c_int {
    crate::panic_guard::guard(|| -> c_int {
        if data.is_null() {
            return 1;
        }
        let ctx = &*(data as *const ProgressSignalCtx);
        let dialog = PROGRESS.with(|table| {
            table.borrow_mut().get_mut(&ctx.id).map(|entry| {
                entry.cancelled = true;
                entry.dialog
            })
        });
        if let Some(dialog) = dialog {
            if !dialog.is_null() {
                gtk_widget_hide(dialog);
            }
        }
        1
    })
    .unwrap_or(1)
}

unsafe extern "C" fn on_progress_destroy(dialog: *mut GtkWidget, data: *mut c_void) {
    crate::panic_guard::guard(|| {
        if data.is_null() {
            return;
        }
        let ctx = &*(data as *const ProgressSignalCtx);
        PROGRESS.with(|table| {
            let remove = table
                .borrow()
                .get(&ctx.id)
                .map_or(false, |entry| entry.dialog == dialog);
            if remove {
                table.borrow_mut().remove(&ctx.id);
            }
        });
    });
}

unsafe fn connect_progress_signals(dialog: *mut GtkWidget, id: u64) {
    let make_ctx = || {
        Box::into_raw(Box::new(ProgressSignalCtx { id })) as *mut c_void
    };
    let cb: GCallback = std::mem::transmute::<
        unsafe extern "C" fn(*mut GtkWidget, c_int, *mut c_void),
        GCallback,
    >(on_progress_response);
    g_signal_connect_data(
        dialog as *mut c_void,
        b"response\0".as_ptr() as *const c_char,
        cb,
        make_ctx(),
        Some(drop_progress_ctx),
        G_CONNECT_DEFAULT,
    );
    let cb: GCallback = std::mem::transmute::<
        unsafe extern "C" fn(*mut GtkWidget, *mut c_void, *mut c_void) -> c_int,
        GCallback,
    >(on_progress_delete_event);
    g_signal_connect_data(
        dialog as *mut c_void,
        b"delete-event\0".as_ptr() as *const c_char,
        cb,
        make_ctx(),
        Some(drop_progress_ctx),
        G_CONNECT_DEFAULT,
    );
    let cb: GCallback = std::mem::transmute::<
        unsafe extern "C" fn(*mut GtkWidget, *mut c_void),
        GCallback,
    >(on_progress_destroy);
    g_signal_connect_data(
        dialog as *mut c_void,
        b"destroy\0".as_ptr() as *const c_char,
        cb,
        make_ctx(),
        Some(drop_progress_ctx),
        G_CONNECT_DEFAULT,
    );
}

pub(super) fn progress_dialog_open(
    backend: &mut Gtk3Backend,
    title: &str,
    label: &str,
    min: i64,
    max: i64,
    cancelable: bool,
) -> u64 {
    if backend.snapshot_path.is_some() {
        eprintln!("rsfusion: snapshot: progress dialog skipped");
        return 0;
    }
    let parent = backend.current_top_window();
    unsafe {
        let dialog = gtk_dialog_new();
        if dialog.is_null() {
            return 0;
        }
        let c_title = support::cstring(title);
        gtk_window_set_title(dialog, c_title.as_ptr());
        // WindowModal semantics: parent interaction is blocked while the
        // caller pumps progress updates, matching Qt's WindowModal / AppKit
        // sheet behaviour.
        configure_modal(dialog, parent);
        gtk_window_set_position(dialog, GTK_WIN_POS_CENTER_ON_PARENT);
        gtk_window_set_default_size(dialog, 360, 120);

        let content = gtk_dialog_get_content_area(dialog);
        gtk_container_set_border_width(content, 10);
        gtk_box_set_spacing(content, 8);
        let c_label = support::cstring(label);
        let label_widget = gtk_label_new(c_label.as_ptr());
        gtk_label_set_xalign(label_widget, 0.0);
        gtk_box_pack_start(content, label_widget, 0, 1, 0);
        let bar = gtk_progress_bar_new();
        gtk_progress_bar_set_show_text(bar, 1);
        gtk_progress_bar_set_fraction(bar, 0.0);
        gtk_box_pack_start(content, bar, 0, 1, 0);
        if cancelable {
            let cancel = support::cstring("_Cancel");
            gtk_dialog_add_button(dialog, cancel.as_ptr(), GTK_RESPONSE_CANCEL);
        }
        // Escape cancels (when cancelable), WM close is handled by
        // delete-event; Enter does not accidentally accept a progress dialog.
        if cancelable {
            rsf_gtk_dialog_bind_keys(dialog, GTK_RESPONSE_CANCEL, 0);
        }

        let id = NEXT_PROGRESS_ID.with(|next| {
            let id = next.get();
            next.set(id.wrapping_add(1).max(1));
            id
        });
        connect_progress_signals(dialog, id);
        PROGRESS.with(|table| {
            table.borrow_mut().insert(
                id,
                ProgressEntry {
                    dialog,
                    label: label_widget,
                    bar,
                    min,
                    max,
                    cancelled: false,
                },
            );
        });
        gtk_widget_show_all(dialog);
        id
    }
}

pub(super) fn progress_dialog_set_value(
    backend: &mut Gtk3Backend,
    id: u64,
    value: i64,
    label: &str,
) {
    let parts = PROGRESS.with(|table| {
        table.borrow().get(&id).map(|entry| {
            (
                entry.bar,
                entry.label,
                entry.min,
                entry.max,
            )
        })
    });
    let Some((bar, label_widget, min, max)) = parts else {
        return;
    };
    let clamped = if min <= max {
        value.clamp(min, max)
    } else {
        value
    };
    let fraction = if max > min {
        (clamped - min) as f64 / (max - min) as f64
    } else {
        0.0
    };
    unsafe {
        gtk_progress_bar_set_fraction(bar, fraction.clamp(0.0, 1.0));
        if !label.is_empty() {
            let c = support::cstring(label);
            gtk_label_set_text(label_widget, c.as_ptr());
        }
    }
    // Pump GTK events and deliver a coalesced Tick so background mpsc
    // messages still reach the view while a progress loop is running.
    backend.pump_nested_nonblocking();
}

pub(super) fn progress_dialog_cancelled(id: u64) -> bool {
    PROGRESS.with(|table| {
        table
            .borrow()
            .get(&id)
            .map_or(false, |entry| entry.cancelled)
    })
}

pub(super) fn progress_dialog_close(id: u64) -> bool {
    let entry = PROGRESS.with(|table| table.borrow_mut().remove(&id));
    let Some(entry) = entry else {
        return false;
    };
    let cancelled = entry.cancelled;
    unsafe {
        if !entry.dialog.is_null() {
            gtk_widget_destroy(entry.dialog);
        }
    }
    cancelled
}

pub(super) fn close_all_progress() {
    let mut entries: Vec<(u64, ProgressEntry)> =
        PROGRESS.with(|table| table.borrow_mut().drain().collect());
    // Newest (innermost) dialogs are torn down first so parent destruction
    // never auto-destroys a child we are about to touch ourselves.
    entries.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, entry) in entries {
        unsafe {
            if !entry.dialog.is_null() {
                gtk_widget_destroy(entry.dialog);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::ffi::GdkRGBA;
    use super::{from_rgba, parse_filter_groups, to_rgba};
    use crate::types::Color;

    #[test]
    fn parses_qt_and_bare_file_filters() {
        let groups = parse_filter_groups("Images (*.png *.jpg);;Text (*.txt)");
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].0, "Images");
        assert_eq!(groups[0].1, vec!["*.png", "*.jpg"]);
        assert_eq!(groups[1].0, "Text");
        assert_eq!(groups[1].1, vec!["*.txt"]);

        let bare = parse_filter_groups("*.rs, *.toml");
        assert_eq!(bare.len(), 1);
        assert_eq!(bare[0].1, vec!["*.rs", "*.toml"]);
    }

    #[test]
    fn maps_colors_to_named_palette_when_exact() {
        assert_eq!(from_rgba(&to_rgba(Color::Inherit)), Color::Black);
        assert_eq!(from_rgba(&to_rgba(Color::Green)), Color::Green);
        assert_eq!(
            from_rgba(&GdkRGBA {
                red: 12.0 / 255.0,
                green: 34.0 / 255.0,
                blue: 56.0 / 255.0,
                alpha: 1.0
            }),
            Color::Custom(12, 34, 56)
        );
    }
}
