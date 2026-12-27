//! Rust-side native Android dialog builders (AlertDialogs, colour/font pickers
//! and modeless progress dialogs). All UI construction and interaction logic
//! lives here; Java only supplies generic listener adapters and UI callbacks.

use super::android_api as api;
use super::bridge::{DialogResponse, HostRuntime};
use super::jni_support::*;
use super::support::{self, guard_if, guard_some, guard_some_ret, if_ok, if_some, when};
use super::runtime::{ProgressPending, ProgressUiState};
use super::theme;
use jni::objects::{GlobalRef, JObject, JValue};
use jni::JNIEnv;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

static NEXT_DIALOG_KEY: AtomicU64 = AtomicU64::new(1);

fn new_dialog_key() -> u64 { NEXT_DIALOG_KEY.fetch_add(1, Ordering::SeqCst).max(1) }

fn call_bool(env: &mut JNIEnv, obj: &JObject<'_>, class: &'static str, name: &'static str, sig: &'static str) -> bool {
    api::j_bool!(env, obj, class, name, sig, &[]).unwrap_or(false)
}

fn can_show(env: &mut JNIEnv, host: &HostRuntime) -> bool {
    !host.shared.is_quit_requested() && api::activity_alive(env, host)
}

fn finish_once(host: &HostRuntime, request_id: u64, once: &Arc<AtomicBool>, code: i32, int_arg: i32, long_arg: i64,
    double_arg: f64, text: Option<String>) {
    guard_if!(once.swap(true, Ordering::SeqCst));
    let _ = host.shared.complete_dialog_request(request_id, DialogResponse {
            code, int_arg, long_arg, double_arg, text,
        });
}

type CallbackBag = Arc<Mutex<Vec<u64>>>;

fn new_bag() -> CallbackBag { Arc::new(Mutex::new(Vec::new())) }

fn register_cb<F>(host: &HostRuntime, bag: &CallbackBag, f: F) -> u64
where
    F: Fn(&mut JNIEnv, &HostRuntime, i32, i64, f64, Option<String>) + Send + Sync + 'static, {
    let id = host.register_callback(f);
    bag.lock().unwrap_or_else(|e| e.into_inner()).push(id);
    id
}

fn cleanup_bag(host: &HostRuntime, bag: &CallbackBag) {
    let ids: Vec<u64> = {
        let mut guard = bag.lock().unwrap_or_else(|e| e.into_inner());
        guard.drain(..).collect()
    };
    ids.into_iter().for_each(|id| { host.unregister_callback(id); });
}

struct CallbackBagGuard<'a> { host: &'a HostRuntime, bag: CallbackBag, armed: bool, }

impl<'a> CallbackBagGuard<'a> {
    fn new(host: &'a HostRuntime, bag: CallbackBag) -> Self { Self { host, bag, armed: true, } }

    fn disarm(&mut self) { self.armed = false; }
}

impl Drop for CallbackBagGuard<'_> {
    fn drop(&mut self) {
        when!(self.armed, cleanup_bag(self.host, &self.bag););
    }
}

fn new_builder<'local>(env: &mut JNIEnv<'local>, host: &HostRuntime) -> Result<JObject<'local>, String> {
    jnew!(env, "android/app/AlertDialog$Builder",
        "(Landroid/content/Context;)V", &[JValue::Object(host.activity.as_obj())])
}

fn builder_set_title(env: &mut JNIEnv, builder: &JObject<'_>, title: &str) -> Result<(), String> {
    let value = jobj_string(env, title)?;
    api::j_ignore!(env, builder, "android/app/AlertDialog$Builder", "setTitle", "(Ljava/lang/CharSequence;)Landroid/app/AlertDialog$Builder;",
        &[JValue::Object(&value)])
}

fn builder_set_message(env: &mut JNIEnv, builder: &JObject<'_>, message: &str) -> Result<(), String> {
    let value = jobj_string(env, message)?;
    api::j_ignore!(env, builder, "android/app/AlertDialog$Builder", "setMessage", "(Ljava/lang/CharSequence;)Landroid/app/AlertDialog$Builder;",
        &[JValue::Object(&value)])
}

fn builder_set_view(env: &mut JNIEnv, builder: &JObject<'_>, view: &JObject<'_>) -> Result<(), String> {
    api::j_ignore!(env, builder, "android/app/AlertDialog$Builder", "setView", "(Landroid/view/View;)Landroid/app/AlertDialog$Builder;",
        &[JValue::Object(view)])
}

fn builder_set_icon(env: &mut JNIEnv, builder: &JObject<'_>, icon_res: i32) -> Result<(), String> {
    api::j_ignore!(env, builder, "android/app/AlertDialog$Builder", "setIcon", "(I)Landroid/app/AlertDialog$Builder;",
        &[JValue::Int(icon_res)])
}

fn builder_set_button(env: &mut JNIEnv, builder: &JObject<'_>, positive: bool, text: &str, callback_id: u64,
    host: &HostRuntime) -> Result<(), String> {
    let label = jobj_string(env, text)?;
    let listener = api::listener_dialog_click(env, host, callback_id)?;
    let method = if positive { "setPositiveButton" } else { "setNegativeButton" };
    api::j_ignore!(env, builder, "android/app/AlertDialog$Builder", method, "(Ljava/lang/CharSequence;Landroid/content/DialogInterface$OnClickListener;)Landroid/app/AlertDialog$Builder;",
        &[JValue::Object(&label), JValue::Object(&listener)])
}

fn builder_create<'local>(env: &mut JNIEnv<'local>, builder: &JObject<'_>) -> Result<JObject<'local>, String> {
    ret_object(jcall!(env, builder, "android/app/AlertDialog$Builder", "create", "()Landroid/app/AlertDialog;", &[])?)
}

fn show_alert(env: &mut JNIEnv, host: &HostRuntime, dialog: &GlobalRef, request_id: u64, once: &Arc<AtomicBool>,
    bag: &CallbackBag) -> Result<(), String> {
    let _ = api::j_void!(env, dialog, "android/app/Dialog", "setCanceledOnTouchOutside", "(Z)V", &[JValue::Bool(0)]);
    let key = new_dialog_key();
    let cancel_cb = register_cb(host, bag, {
        let once = Arc::clone(once);
        move |_env, host, _i, _l, _d, _t| {
            finish_once(host, request_id, &once, 0, 0, 0, 0.0, None);
        }
    });
    let cancel_listener = api::listener_dialog_cancel(env, host, cancel_cb)?;
    api::j_void!(env, dialog, "android/app/Dialog", "setOnCancelListener", "(Landroid/content/DialogInterface$OnCancelListener;)V",
        &[JValue::Object(&cancel_listener)])?;
    let dismiss_cb = register_cb(host, bag, {
        let once = Arc::clone(once);
        let bag = Arc::clone(bag);
        move |_env, host, _i, _l, _d, _t| {
            support::lock_or_recover!(host.ui_state.active_dialogs).remove(&key);
            finish_once(host, request_id, &once, 0, 0, 0, 0.0, None);
            cleanup_bag(host, &bag);
        }
    });
    let dismiss_listener = api::listener_dialog_dismiss(env, host, dismiss_cb)?;
    api::j_void!(env, dialog, "android/app/Dialog", "setOnDismissListener", "(Landroid/content/DialogInterface$OnDismissListener;)V",
        &[JValue::Object(&dismiss_listener)])?;
    support::lock_or_recover!(host.ui_state.active_dialogs).insert(key, dialog.clone());
    if let Err(err) = api::j_void!(env, dialog, "android/app/Dialog", "show", "()V", &[]) {
        support::lock_or_recover!(host.ui_state.active_dialogs).remove(&key);
        cleanup_bag(host, bag);
        finish_once(host, request_id, once, 0, 0, 0, 0.0, None);
        return Err(format!("AlertDialog show failed: {err}"));
    }
    Ok(())
}



fn dialog_column<'local>(env: &mut JNIEnv<'local>, host: &HostRuntime) -> Result<JObject<'local>, String> {
    let layout = api::make_linear(env, host, true, false)?;
    let (pad, pad_v) = (api::dp(host, 16.0), api::dp(host, 8.0));
    api::set_padding(env, &layout, pad, pad_v, pad, pad_v)?;
    Ok(layout)
}





fn set_field_description(env: &mut JNIEnv, field: &JObject<'_>, label: &str, title: &str) {
    let description = if !label.is_empty() {
        label.to_string()
    } else if !title.is_empty() {
        title.to_string()
    } else {
        "Text input".to_string()
    };
    let _ = api::set_content_description(env, field, &description);
}

fn attach_done_submit(env: &mut JNIEnv, host: &HostRuntime, field: &GlobalRef, dialog: &GlobalRef, bag: &CallbackBag) {
    let dialog = dialog.clone();
    let callback_id = register_cb(host, bag, move |env, _host, _i, _l, _d, _t| {
        if let Ok(button) = api::j_obj!(env, &dialog, "android/app/AlertDialog", "getButton", "(I)Landroid/widget/Button;",
            &[JValue::Int(-1)]) {
            if !button.is_null() && call_bool(env, &button, "android/view/View", "isEnabled", "()Z") {
                let _ = api::j_ignore!(env, &button, "android/view/View", "performClick", "()Z", &[]);
            }
        }
    });
    if let Ok(listener) = api::listener_ui_editor_done(env, host, callback_id) {
        let _ = api::j_void!(env, field, "android/widget/TextView", "setOnEditorActionListener", "(Landroid/widget/TextView$OnEditorActionListener;)V",
            &[JValue::Object(&listener)]);
    }
}

fn focus_input(env: &mut JNIEnv, host: &HostRuntime, field: &GlobalRef, show_keyboard: bool, bag: &CallbackBag) {
    let _ = api::j_ignore!(env, field.as_obj(), "android/view/View", "requestFocus", "()Z", &[]);
    if show_keyboard {
        let field_global = field.clone();
        let callback_id = register_cb(host, bag, move |env, host, _i, _l, _d, _t| {
            api::show_soft_keyboard(env, host, &field_global);
        });
        if let Ok(runnable) = api::listener_runnable(env, host, callback_id) {
            let _ = api::j_ignore!(env, field.as_obj(), "android/view/View", "post", "(Ljava/lang/Runnable;)Z",
                &[JValue::Object(&runnable)]);
        }
    }
}

fn add_ok_cancel(env: &mut JNIEnv, host: &HostRuntime, builder: &JObject<'_>, request_id: u64, once: &Arc<AtomicBool>,
    bag: &CallbackBag,
    ok_action: Option<Arc<dyn Fn(&mut JNIEnv, &HostRuntime, &Arc<AtomicBool>) + Send + Sync>>) -> Result<(), String> {
    let ok_cb = register_cb(host, bag, {
        let once = Arc::clone(once);
        move |env, host, _i, _l, _d, _t| {
            if let Some(action) = &ok_action {
                action(env, host, &once);
            } else {
                finish_once(host, request_id, &once, 1, 0, 0, 0.0, None);
            }
        }
    });
    builder_set_button(env, builder, true, "OK", ok_cb, host)?;
    let cancel_cb = register_cb(host, bag, {
        let once = Arc::clone(once);
        move |_env, host, _i, _l, _d, _t| {
            finish_once(host, request_id, &once, 0, 0, 0, 0.0, None);
        }
    });
    builder_set_button(env, builder, false, "Cancel", cancel_cb, host)
}

fn show_dialog_ui_with<F, P>(host: &HostRuntime, request_id: u64, build: F, post: P) -> Result<(), String>
where
    F: FnOnce(&mut JNIEnv, &HostRuntime, &JObject, &Arc<AtomicBool>, &CallbackBag) -> Result<(), String>
        + Send + 'static,
    P: FnOnce(&mut JNIEnv, &HostRuntime, &GlobalRef, &Arc<AtomicBool>, &CallbackBag) + Send + 'static, {
    host.call_ui(move |env, host| {
        let once = Arc::new(AtomicBool::new(false));
        if !can_show(env, host) {
            finish_once(host, request_id, &once, 0, 0, 0, 0.0, None);
            return Ok(());
        }
        let builder = new_builder(env, host)?;
        let bag = new_bag();
        let mut bag_guard = CallbackBagGuard::new(host, Arc::clone(&bag));
        build(env, host, &builder, &once, &bag)?;
        let dialog = builder_create(env, &builder)?;
        let global = global_ref(env, &dialog)?;
        let result = show_alert(env, host, &global, request_id, &once, &bag);
        if result.is_ok() {
            bag_guard.disarm();
            when!(!once.load(Ordering::SeqCst), post(env, host, &global, &once, &bag););
        }
        result
    })
}

fn show_dialog_ui<F>(host: &HostRuntime, request_id: u64, build: F) -> Result<(), String>
where
    F: FnOnce(&mut JNIEnv, &HostRuntime, &JObject, &Arc<AtomicBool>, &CallbackBag) -> Result<(), String>+ Send+ 'static,
{
    show_dialog_ui_with(host, request_id, build, |_, _, _, _, _| {})
}

fn show_input_dialog<F>(host: &HostRuntime, request_id: u64, title: &str, label: &str, initial: &str, input_type: i32,
    password: bool, finish_input: F) -> Result<(), String>
where
    F: Fn(&mut JNIEnv, &HostRuntime, &Arc<AtomicBool>, &str) + Send + Sync + 'static, {
    let title = title.to_string();
    let label = label.to_string();
    let initial = initial.to_string();
    let field_slot: Arc<Mutex<Option<GlobalRef>>> = Arc::new(Mutex::new(None));
    let field_build = Arc::clone(&field_slot);
    let field_post = Arc::clone(&field_slot);
    show_dialog_ui_with(host, request_id, move |env, host, builder, once, bag| {
        let view = dialog_column(env, host)?;
        if !label.is_empty() {
            let lbl = api::make_label(env, host, &label, 14.0)?;
            api::add_wrapped(env, &view, &lbl)?;
        }
        let field = api::make_edit(env, host, &initial, input_type)?;
        if password {
            if_ok!(method = jcall_static!(env, "android/text/method/PasswordTransformationMethod",
                "getInstance", "()Landroid/text/method/PasswordTransformationMethod;", &[]).and_then(ret_object),
                let _ = api::j_void!(env, &field, "android/widget/TextView", "setTransformationMethod",
                    "(Landroid/text/method/TransformationMethod;)V", &[JValue::Object(&method)]););
        }
        api::add_wrapped(env, &view, &field)?;
        builder_set_title(env, builder, &title)?;
        builder_set_view(env, builder, &view)?;
        let field_global = global_ref(env, &field)?;
        if_ok!(mut slot = field_build.lock(), *slot = Some(field_global.clone()););
        let field_submit = field_global.clone();
        let finish_input = Arc::new(finish_input);
        let submit = Arc::new(move |env: &mut JNIEnv, host: &HostRuntime, once: &Arc<AtomicBool>| {
            let raw = api::get_text(env, &field_submit);
            finish_input(env, host, once, &raw);
        });
        add_ok_cancel(env, host, builder, request_id, once, bag, Some(submit))?;
        set_field_description(env, &field, &label, &title);
        Ok(())
    }, move |env, host, dialog, once, bag| {
        guard_if!(once.load(Ordering::SeqCst));
        guard_some!(field = field_post.lock().ok().and_then(|slot| slot.clone()));
        attach_done_submit(env, host, &field, dialog, bag);
        focus_input(env, host, &field, true, bag);
    })
}

// ---- Message / confirm / input dialogs ------------------------------------

pub(super) fn show_msgbox(host: &HostRuntime, request_id: u64, kind: i32, title: &str, message: &str,
) -> Result<(), String> {
    let title = title.to_string();
    let message = message.to_string();
    show_dialog_ui(host, request_id, move |env, host, builder, once, bag| {
        when!(!title.is_empty(), builder_set_title(env, builder, &title)?;);
        builder_set_message(env, builder, &message)?;
        let icon_name = if kind == 0 { "ic_dialog_info" } else { "ic_dialog_alert" };
        if let Ok(icon) = jget_static!(env, "android/R$drawable", icon_name, "I").and_then(ret_int) {
            let _ = builder_set_icon(env, builder, icon);
        }
        let ok_cb = register_cb(host, bag, {
            let once = Arc::clone(once);
            move |_env, host, _i, _l, _d, _t| {
                finish_once(host, request_id, &once, 1, 0, 0, 0.0, None);
            }
        });
        builder_set_button(env, builder, true, "OK", ok_cb, host)
    })
}

pub(super) fn show_confirm(host: &HostRuntime, request_id: u64, title: &str, message: &str) -> Result<(), String> {
    let title = title.to_string();
    let message = message.to_string();
    show_dialog_ui(host, request_id, move |env, host, builder, once, bag| {
        builder_set_title(env, builder, &title)?;
        builder_set_message(env, builder, &message)?;
        add_ok_cancel(env, host, builder, request_id, once, bag, None)
    })
}

pub(super) fn show_input_text(host: &HostRuntime, request_id: u64, title: &str, label: &str, initial: &str,
    password: bool) -> Result<(), String> {
    let input_type = (if password { 0x1 | 0x80 } else { 0x1 }) | 0x80000;
    show_input_dialog(host, request_id, title, label, initial, input_type, password, move |env, host, once, raw| {
            finish_once(host, request_id, once, 1, 0, 0, 0.0, Some(raw.to_string()));
            let _ = env;
        })
}

fn parse_long_strict(text: &str) -> Option<i64> {
    let cleaned = text.trim().replace('\u{a0}', "");
    guard_if!(cleaned.is_empty(), None);
    let digits = cleaned.strip_prefix('+').or_else(|| cleaned.strip_prefix('-')).unwrap_or(&cleaned);
    guard_if!(digits.is_empty(), None);
    let mut cleaned_value = cleaned.clone();
    if digits.contains(',') {
        let mut groups = digits.split(',');
        let first = groups.next()?;
        guard_if!(first.is_empty() || first.len() > 3 || !first.chars().all(|c| c.is_ascii_digit()), None);
        for group in groups {
            guard_if!(group.len() != 3 || !group.chars().all(|c| c.is_ascii_digit()), None);
        }
        cleaned_value = cleaned.replace(',', "");
    }
    cleaned_value.parse::<i64>().ok()
}

fn parse_double_text(text: &str) -> Option<f64> {
    let cleaned = text.trim().replace('\u{a0}', "");
    if_ok!(value = cleaned.parse::<f64>(), guard_if!(value.is_finite(), Some(value)););
    if_ok!(value = cleaned.replace(',', ".").parse::<f64>(), guard_if!(value.is_finite(), Some(value)););
    None
}

fn clamp_long(value: i64, min: i64, max: i64) -> i64 { if min <= max { value.max(min).min(max) } else { value } }

fn clamp_double(value: f64, min: f64, max: f64) -> f64 {
    if min.is_finite() && max.is_finite() && min <= max { value.max(min).min(max) } else { value }
}

fn format_double_fixed(value: f64, decimals: i32) -> String { format!("{:.*}", decimals.clamp(0, 20) as usize, value) }

pub(super) fn show_input_int(host: &HostRuntime, request_id: u64, title: &str, label: &str, initial: i64, min: i64,
    max: i64) -> Result<(), String> {
    show_input_dialog(host, request_id, title, label, &initial.to_string(), 0x2 | 0x1000, false,
        move |_env, host, once, raw| {
            let parsed = parse_long_strict(raw).unwrap_or(initial);
            let value = clamp_long(parsed, min, max);
            finish_once(host, request_id, once, 1, 0, value, 0.0, None);
        })
}

pub(super) fn show_input_double(host: &HostRuntime, request_id: u64, title: &str, label: &str, initial: f64, min: f64,
    max: f64, decimals: i32) -> Result<(), String> {
    let initial_text = format_double_fixed(initial, decimals);
    show_input_dialog(host, request_id, title, label, &initial_text, 0x2 | 0x2000 | 0x1000, false,
        move |_env, host, once, raw| {
            let mut value = parse_double_text(raw).unwrap_or(initial);
            when!(!value.is_finite(), value = initial;);
            let value = clamp_double(value, min, max);
            finish_once(host, request_id, once, 1, 0, 0, value, None);
        })
}

fn selectable_item_resource_id(env: &mut JNIEnv, host: &HostRuntime) -> Option<i32> {
    let theme_obj = api::j_obj!(env, host.activity.as_obj(), "android/view/ContextThemeWrapper", "getTheme", "()Landroid/content/res/Resources$Theme;",
        &[]).ok()?;
    let attr = jget_static!(env, "android/R$attr", "selectableItemBackground", "I").and_then(ret_int).ok()?;
    let tv = jnew!(env, "android/util/TypedValue", "()V", &[]).ok()?;
    let resolved = api::j_bool!(env, &theme_obj, "android/content/res/Resources$Theme", "resolveAttribute", "(ILandroid/util/TypedValue;Z)Z",
        &[JValue::Int(attr), JValue::Object(&tv), JValue::Bool(1)]).ok()?;
    guard_if!(!resolved, None);
    let resource_id = ret_int(jget_field!(env, &tv, "android/util/TypedValue", "resourceId", "I").ok()?).ok()?;
    (resource_id != 0).then_some(resource_id)
}

fn add_option_row(env: &mut JNIEnv, host: &HostRuntime, list: &JObject<'_>, text: &str, enabled: bool, checked: bool,
    item_style: bool, ripple: Option<i32>, callback: Option<(u64, i32)>) -> Result<(), String> {
    let row = api::new_view(env, "android/widget/TextView", host)?;
    let row_text = if checked {
        format!("\u{2713} {text}")
    } else {
        text.to_string()
    };
    api::set_text(env, &row, &row_text)?;
    api::j_void!(env, &row, "android/widget/TextView", "setTextSize", "(IF)V",
        &[JValue::Int(0), JValue::Float(host.android_theme.resolved_text_size_px(15.0)), ])?;
    if item_style {
        api::set_text_color(env, &row, host.android_theme.foreground)?;
        let center_v = api::gravity(env, "CENTER_VERTICAL");
        api::set_gravity(env, &row, "android/widget/TextView", center_v)?;
        api::set_minimum_size(env, &row, 0, api::dp(host, 48.0))?;
        api::set_padding(env, &row, api::dp(host, 8.0), api::dp(host, 12.0), api::dp(host, 8.0), api::dp(host, 12.0))?;
        api::j_void!(env, &row, "android/view/View", "setClickable", "(Z)V", &[JValue::Bool(1)])?;
        api::j_void!(env, &row, "android/view/View", "setFocusable", "(Z)V", &[JValue::Bool(1)])?;
        api::set_content_description(env, &row, &row_text)?;
    } else {
        api::set_text_color(env, &row, if enabled { host.android_theme.foreground } else {
            host.android_theme.muted_foreground
        })?;
        api::j_void!(env, &row, "android/view/View", "setAlpha", "(F)V",
            &[JValue::Float(if enabled { 1.0 } else { 0.55 })])?;
        api::set_padding(env, &row, api::dp(host, 20.0), api::dp(host, 14.0), api::dp(host, 20.0), api::dp(host, 14.0))?;
        api::j_void!(env, &row, "android/view/View", "setEnabled", "(Z)V", &[JValue::Bool(bool_arg(enabled))])?;
        api::j_void!(env, &row, "android/view/View", "setFocusable", "(Z)V", &[JValue::Bool(bool_arg(enabled))])?;
    }
    if let Some((callback, tag)) = callback {
        if let Ok(listener) = api::listener_ui_click(env, host, callback, tag) {
            let _ = api::j_void!(env, &row, "android/view/View", "setOnClickListener", "(Landroid/view/View$OnClickListener;)V",
                &[JValue::Object(&listener)]);
        }
    }
    if let Some(resource_id) = ripple {
        let _ = api::j_void!(env, &row, "android/view/View", "setBackgroundResource", "(I)V",
            &[JValue::Int(resource_id)]);
    }
    let params = api::wrap_params(env)?;
    api::add_view(env, list, &row, Some(&params))
}

fn show_option_dialog(host: &HostRuntime, request_id: u64, title: &str, label: &str, labels: &[String],
    enabled: &[bool], checked_index: i32, item_style: bool, wrap_scroll: bool,
    map_selection: impl Fn(i32) -> i32 + Send + Sync + 'static) -> Result<(), String> {
    if labels.is_empty() {
        let once = Arc::new(AtomicBool::new(false));
        finish_once(host, request_id, &once, 0, 0, 0, 0.0, None);
        return Ok(());
    }
    let title = title.to_string();
    let label = label.to_string();
    let labels = labels.to_vec();
    let enabled = enabled.to_vec();
    let dialog_slot: Arc<Mutex<Option<GlobalRef>>> = Arc::new(Mutex::new(None));
    let dialog_build = Arc::clone(&dialog_slot);
    let dialog_post = Arc::clone(&dialog_slot);
    show_dialog_ui_with(host, request_id, move |env, host, builder, once, bag| {
        when!(!title.is_empty(), builder_set_title(env, builder, &title)?;);
        let view = dialog_column(env, host)?;
        if !label.is_empty() {
            let lbl = api::make_label(env, host, &label, 14.0)?;
            api::add_linear_spaced(env, &view, &lbl, -1, -2, 0.0, 0, api::dp(host, 4.0))?;
        }
        let list = api::make_linear(env, host, true, false)?;
        let row_cb = register_cb(host, bag, {
            let once = Arc::clone(once);
            let dialog_slot = Arc::clone(&dialog_build);
            move |env, host, int_arg, _l, _d, _t| {
                finish_once(host, request_id, &once, 1, map_selection(int_arg), 0, 0.0, None);
                if let Ok(guard) = dialog_slot.lock() {
                    if let Some(dialog) = guard.as_ref() {
                        let _ = api::j_void!(env, dialog, "android/app/Dialog", "dismiss", "()V", &[]);
                    }
                }
            }
        });
        let ripple_id = selectable_item_resource_id(env, host);
        for (index, text) in labels.iter().enumerate() {
            let is_enabled = enabled.get(index).copied().unwrap_or(item_style);
            local_frame(env, |env| {
                add_option_row(env, host, &list, text, is_enabled, index as i32 == checked_index, item_style, ripple_id,
                    is_enabled.then_some((row_cb, index as i32)))
            })?;
        }
        if wrap_scroll {
            let scroll = api::new_view(env, "android/widget/ScrollView", host)?;
            api::add_frame(env, &scroll, &list, -1, -2)?;
            api::add_wrapped(env, &view, &scroll)?;
        } else {
            api::add_wrapped(env, &view, &list)?;
        }
        builder_set_view(env, builder, &view)?;
        let cancel_cb = register_cb(host, bag, {
            let once = Arc::clone(once);
            move |_env, host, _i, _l, _d, _t| {
                finish_once(host, request_id, &once, 0, 0, 0, 0.0, None);
            }
        });
        builder_set_button(env, builder, false, "Cancel", cancel_cb, host)?;
        Ok(())
    }, move |_env, _host, dialog, once, _bag| {
        guard_if!(once.load(Ordering::SeqCst));
        if_ok!(mut slot = dialog_post.lock(), *slot = Some(dialog.clone()););
    })
}

pub(super) fn show_input_item(host: &HostRuntime, request_id: u64, title: &str, label: &str, items: &[String],
    current: i32, editable: bool) -> Result<(), String> {
    guard_if!(items.is_empty(), Ok(()));
    let clamped_current = current.max(0).min(items.len() as i32 - 1);
    if editable {
        let selected = items[clamped_current as usize].clone();
        let items = items.to_vec();
        return show_input_dialog(host, request_id, title, label, &selected, 0x1, false, move |_env, host, once, raw| {
                let index = items.iter().position(|item| item == raw).map(|index| index as i32)
                    .unwrap_or(clamped_current);
                finish_once(host, request_id, once, 1, index, 0, 0.0, None);
            });
    }
    show_option_dialog(host, request_id, title, label, items, &vec![true; items.len()], clamped_current, true, false,
        |index| index)
}

// ---- Context menu ----------------------------------------------------------

pub(super) fn show_context_menu(host: &HostRuntime, request_id: u64, labels: &[String], enabled: &[bool],
    original_indices: &[i32]) -> Result<(), String> {
    let original_indices = original_indices.to_vec();
    show_option_dialog(host, request_id, "", "", labels, enabled, -1, false, true, move |int_arg| {
            original_indices.get(int_arg.max(0) as usize).copied().unwrap_or(int_arg)
        })
}

// ---- Colour picker ---------------------------------------------------------

struct ColorViews {
    preset: GlobalRef, seek_r: GlobalRef, seek_g: GlobalRef, seek_b: GlobalRef, value_r: GlobalRef, value_g: GlobalRef,
    value_b: GlobalRef, hex: GlobalRef, preview: GlobalRef,
}

fn seek_progress(env: &mut JNIEnv, seek: &GlobalRef) -> i32 {
    api::j_i32!(env, seek, "android/widget/ProgressBar", "getProgress", "()I", &[]).unwrap_or(0)
}

fn color_values(env: &mut JNIEnv, views: &ColorViews) -> (i32, i32, i32) {
    (seek_progress(env, &views.seek_r), seek_progress(env, &views.seek_g), seek_progress(env, &views.seek_b))
}

fn set_seek_rgb(env: &mut JNIEnv, views: &ColorViews, rgb: i32) {
    for (seek, value) in [(&views.seek_r, (rgb >> 16) & 0xFF), (&views.seek_g, (rgb >> 8) & 0xFF),
        (&views.seek_b, rgb & 0xFF)] {
        let _ = api::j_void!(env, seek, "android/widget/ProgressBar", "setProgress", "(I)V", &[JValue::Int(value)]);
    }
}

fn named_color_rgb(kind: i32) -> i32 {
    match kind { 1 => 0x000000, 2 => 0xFFFFFF, 3 => 0xFF0000, 4 => 0x008000, 5 => 0x0000FF, _ => 0x000000, }
}

fn refresh_color(env: &mut JNIEnv, host: &HostRuntime, views: &ColorViews) {
    let (r, g, b) = color_values(env, views);
    for (value, n) in [(&views.value_r, r), (&views.value_g, g), (&views.value_b, b)] {
        let _ = api::set_text(env, value, &n.to_string());
    }
    let hex_value = format!("#{r:02X}{g:02X}{b:02X}");
    let _ = api::set_text(env, &views.hex, &hex_value);
    let _ = api::set_content_description(env, &views.hex, &format!("Hex color {hex_value}"));
    if let Ok(preview) = jnew!(env, "android/graphics/drawable/GradientDrawable", "()V", &[]) {
        let _ = api::j_void!(env, &preview, "android/graphics/drawable/GradientDrawable", "setShape", "(I)V",
            &[JValue::Int(0)]);
        let _ = api::j_void!(env, &preview, "android/graphics/drawable/GradientDrawable", "setColor", "(I)V",
            &[JValue::Int(api::color_from_rgb(r, g, b))]);
        let _ = api::j_void!(env, &preview, "android/graphics/drawable/GradientDrawable", "setStroke", "(II)V",
            &[JValue::Int(api::dp(host, 1.0).max(1)), JValue::Int(host.android_theme.border)]);
        let _ = api::set_background_drawable(env, &views.preview, Some(&preview));
    }
    let _ = api::set_content_description(env, &views.preview, &format!("Color preview {hex_value} RGB {r}, {g}, {b}"));
}



pub(super) fn show_color(host: &HostRuntime, request_id: u64, initial_kind: i32, initial_rgb: i32,
) -> Result<(), String> {
    show_dialog_ui(host, request_id, move |env, host, builder, once, bag| {
        let kind = initial_kind.clamp(0, 6);
        let rgb = if kind == 0 {
            host.android_theme.foreground & 0x00FF_FFFF
        } else if kind == 6 {
            initial_rgb & 0x00FF_FFFF
        } else {
            named_color_rgb(kind)
        };
        let view = dialog_column(env, host)?;
        let preset_label = api::make_label(env, host, "Preset", 14.0)?;
        api::add_wrapped(env, &view, &preset_label)?;
        let presets: Vec<String> = ["Default (Inherit)", "Black", "White", "Red", "Green", "Blue", "Custom"]
            .into_iter().map(str::to_string).collect();
        let spinner = api::make_spinner(env, host, &presets)?;
        api::j_void!(env, &spinner, "android/widget/AdapterView", "setSelection", "(I)V", &[JValue::Int(kind)])?;
        api::set_content_description(env, &spinner, "Color preset")?;
        api::add_wrapped(env, &view, &spinner)?;

        let preview_wrap = api::make_linear(env, host, false, true)?;
        let preview = api::new_view(env, "android/view/View", host)?;
        api::set_content_description(env, &preview, "Color preview")?;
        let child_h = api::dp(host, 32.0);
        api::add_linear(env, &preview_wrap, &preview, -1, child_h, 0.0)?;
        let margin = api::dp(host, 8.0);
        api::add_linear_spaced(env, &view, &preview_wrap, -1, child_h, 0.0, margin, margin)?;

        let make_slider_row = |env: &mut JNIEnv, host: &HostRuntime, view: &JObject<'_>, name: &str|
            -> Result<(GlobalRef, GlobalRef), String> {
            let row = api::make_linear(env, host, false, true)?;
            let name_label = api::make_label(env, host, name, 14.0)?;
            api::add_linear(env, &row, &name_label, api::dp(host, 20.0), -2, 0.0)?;
            let bar = api::new_view(env, "android/widget/SeekBar", host)?;
            api::j_void!(env, &bar, "android/widget/ProgressBar", "setMax", "(I)V", &[JValue::Int(255)])?;
            api::set_content_description(env, &bar, &format!("{name} channel"))?;
            api::add_linear(env, &row, &bar, 0, -2, 1.0)?;
            let value = api::make_label(env, host, "0", 14.0)?;
            api::add_linear(env, &row, &value, api::dp(host, 42.0), -2, 0.0)?;
            api::add_wrapped(env, view, &row)?;
            Ok((global_ref(env, &bar)?, global_ref(env, &value)?))
        };
        let (seek_r, value_r) = make_slider_row(env, host, &view, "R")?;
        let (seek_g, value_g) = make_slider_row(env, host, &view, "G")?;
        let (seek_b, value_b) = make_slider_row(env, host, &view, "B")?;
        let hex = api::make_label(env, host, "#000000", 14.0)?;
        api::set_content_description(env, &hex, "Hex color value")?;
        api::add_wrapped(env, &view, &hex)?;
        let views = Arc::new(ColorViews {
            preset: global_ref(env, &spinner)?, seek_r, seek_g, seek_b, value_r, value_g, value_b,
            hex: global_ref(env, &hex)?, preview: global_ref(env, &preview)?,
        });
        let updating = Arc::new(AtomicBool::new(true));
        set_seek_rgb(env, &views, rgb);
        refresh_color(env, host, &views);
        updating.store(false, Ordering::SeqCst);
        {
            let refs = Arc::clone(&views);
            let updating = Arc::clone(&updating);
            let callback = register_cb(host, bag, move |env, host, _i, _l, _d, _t| {
                guard_if!(updating.load(Ordering::SeqCst));
                if let Ok(position) = api::j_i32!(env, &refs.preset, "android/widget/AdapterView", "getSelectedItemPosition", "()I", &[]) {
                    if position != 6 {
                        updating.store(true, Ordering::SeqCst);
                        let _ = api::j_void!(env, &refs.preset, "android/widget/AdapterView", "setSelection", "(I)V", &[JValue::Int(6)]);
                        updating.store(false, Ordering::SeqCst);
                    }
                }
                refresh_color(env, host, &refs);
            });
            let listener = api::listener_ui_seek(env, host, callback)?;
            [&views.seek_r, &views.seek_g, &views.seek_b].into_iter().for_each(|seek| {
                let _ = api::j_void!(env, seek, "android/widget/SeekBar", "setOnSeekBarChangeListener", "(Landroid/widget/SeekBar$OnSeekBarChangeListener;)V",
                    &[JValue::Object(&listener)]);
            });
        }
        let preset_cb = register_cb(host, bag, {
            let refs = Arc::clone(&views);
            let updating = Arc::clone(&updating);
            move |env, host, position, _l, _d, _t| {
                guard_if!(updating.load(Ordering::SeqCst));
                updating.store(true, Ordering::SeqCst);
                if position != 6 {
                    let chosen = if position == 0 { host.android_theme.foreground & 0x00FF_FFFF } else {
                        named_color_rgb(position)
                    };
                    set_seek_rgb(env, &refs, chosen);
                }
                refresh_color(env, host, &refs);
                updating.store(false, Ordering::SeqCst);
            }
        });
        let preset_listener = api::listener_ui_item_selected(env, host, preset_cb)?;
        api::j_void!(env, &views.preset, "android/widget/AdapterView", "setOnItemSelectedListener", "(Landroid/widget/AdapterView$OnItemSelectedListener;)V",
            &[JValue::Object(&preset_listener)])?;
        builder_set_title(env, builder, "Select Colour")?;
        builder_set_view(env, builder, &view)?;
        let submit_views = Arc::clone(&views);
        let submit = Arc::new(move |env: &mut JNIEnv, host: &HostRuntime, once: &Arc<AtomicBool>| {
            let mut position = api::j_i32!(env, &submit_views.preset, "android/widget/AdapterView", "getSelectedItemPosition", "()I", &[]).unwrap_or(0);
            when!(!(0..=6).contains(&position), position = 0;);
            let (r, g, b) = color_values(env, &submit_views);
            let rgb_packed = ((r as i64) << 16) | ((g as i64) << 8) | b as i64;
            let arg = if position == 6 {
                rgb_packed
            } else if position == 0 {
                0
            } else {
                named_color_rgb(position) as i64 & 0xFFFFFF
            };
            finish_once(host, request_id, once, 1, position, arg, 0.0, None);
        });
        add_ok_cancel(env, host, builder, request_id, once, bag, Some(submit))
    })
}

// ---- Font picker -----------------------------------------------------------

struct FontViews {
    family_spinner: GlobalRef, size_field: GlobalRef, size_slider: GlobalRef, bold: GlobalRef, italic: GlobalRef,
    underline: GlobalRef, strikeout: GlobalRef, preview: GlobalRef,
}

fn refresh_font_preview(env: &mut JNIEnv, host: &HostRuntime, views: &FontViews, families: &[String], default_size: i32) {
    let family_idx = api::j_i32!(env, &views.family_spinner, "android/widget/AdapterView", "getSelectedItemPosition", "()I",
        &[]).unwrap_or(0);
    let family = families.get(family_idx.max(0) as usize).cloned().unwrap_or_else(|| "sans-serif".to_string());
    let size_text = api::get_text(env, &views.size_field);
    let parsed_size = parse_long_strict(&size_text).and_then(|v| (1..=512).contains(&v).then_some(v as i32));
    let effective_size = parsed_size.unwrap_or(default_size.clamp(1, 512));
    let bold = call_bool(env, &views.bold, "android/widget/CompoundButton", "isChecked", "()Z");
    let italic = call_bool(env, &views.italic, "android/widget/CompoundButton", "isChecked", "()Z");
    let underline = call_bool(env, &views.underline, "android/widget/CompoundButton", "isChecked", "()Z");
    let strikeout = call_bool(env, &views.strikeout, "android/widget/CompoundButton", "isChecked", "()Z");
    if let Ok(tf) = theme::typeface_for(env, &family, bold, italic) {
        let _ = api::j_void!(env, &views.preview, "android/widget/TextView", "setTypeface", "(Landroid/graphics/Typeface;)V",
            &[JValue::Object(&tf)]);
    }
    let preview_sp = (effective_size as f32 * 0.75).clamp(8.0, 40.0);
    let _ = api::j_void!(env, &views.preview, "android/widget/TextView", "setTextSize", "(IF)V",
        &[JValue::Int(2), JValue::Float(preview_sp)]);
    let mut flags = api::j_i32!(env, &views.preview, "android/widget/TextView", "getPaintFlags", "()I", &[]).unwrap_or(0);
    if underline {
        flags |= 8;
    } else {
        flags &= !8;
    }
    if strikeout {
        flags |= 16;
    } else {
        flags &= !16;
    }
    let _ = api::j_void!(env, &views.preview, "android/widget/TextView", "setPaintFlags", "(I)V", &[JValue::Int(flags)]);
    let mut description = format!("Font preview {family}, {effective_size} point");
    when!(bold, description.push_str(", bold"););
    when!(italic, description.push_str(", italic"););
    when!(underline, description.push_str(", underline"););
    when!(strikeout, description.push_str(", strikeout"););
    let _ = api::set_content_description(env, &views.preview, &description);
    let _ = host;
}



fn preview_cb(views: &Arc<FontViews>, families: &Arc<Vec<String>>, point_size: i32,
) -> impl Fn(&mut JNIEnv, &HostRuntime, i32, i64, f64, Option<String>) + Send + Sync {
    let views = Arc::clone(views);
    let families = Arc::clone(families);
    move |env, host, _i, _l, _d, _t| {
        refresh_font_preview(env, host, &views, &families, point_size);
    }
}

pub(super) fn show_font(host: &HostRuntime, request_id: u64, family: &str, point_size: i32, bold: bool, italic: bool,
    underline: bool, strikeout: bool) -> Result<(), String> {
    let family = family.to_string();
    let field_slot: Arc<Mutex<Option<GlobalRef>>> = Arc::new(Mutex::new(None));
    let field_build = Arc::clone(&field_slot);
    let field_post = Arc::clone(&field_slot);
    show_dialog_ui_with(host, request_id, move |env, host, builder, once, bag| {
            let mut family_labels = vec!["Sans Serif".to_string(), "Serif".to_string(), "Monospace".to_string()];
            let mut family_values = vec!["sans-serif".to_string(), "serif".to_string(), "monospace".to_string()];
            let mut selected_family = 0i32;
            let initial_family = family.trim().to_string();
            let lower = initial_family.to_ascii_lowercase();
            if lower == "serif" {
                selected_family = 1;
            } else if lower == "monospace" || lower == "mono" {
                selected_family = 2;
            } else if !lower.is_empty()
                && !matches!(lower.as_str(), "sans-serif" | "sans serif" | "system" | "system-ui")
            {
                family_labels.push(initial_family.clone());
                family_values.push(initial_family);
                selected_family = 3;
            }
            let view = dialog_column(env, host)?;
            let family_label = api::make_label(env, host, "Family", 14.0)?;
            api::add_wrapped(env, &view, &family_label)?;
            let family_spinner = api::make_spinner(env, host, &family_labels)?;
            api::j_void!(env, &family_spinner, "android/widget/AdapterView", "setSelection", "(I)V",
                &[JValue::Int(selected_family)])?;
            api::set_content_description(env, &family_spinner, "Font family")?;
            api::add_wrapped(env, &view, &family_spinner)?;

            let size_row = api::make_linear(env, host, false, true)?;
            let size_label = api::make_label(env, host, "Size", 14.0)?;
            api::add_linear(env, &size_row, &size_label, api::dp(host, 44.0), -2, 0.0)?;
            let size_field = api::make_edit(env, host, &point_size.to_string(), 0x2)?;
            api::set_content_description(env, &size_field, "Font size")?;
            *support::lock_or_recover!(field_build) = Some(global_ref(env, &size_field)?);
            api::add_linear(env, &size_row, &size_field, api::dp(host, 72.0), -2, 0.0)?;
            let size_slider = api::new_view(env, "android/widget/SeekBar", host)?;
            api::set_content_description(env, &size_slider, "Font size slider")?;
            api::j_void!(env, &size_slider, "android/widget/ProgressBar", "setMax", "(I)V", &[JValue::Int(511)])?;
            api::j_void!(env, &size_slider, "android/widget/ProgressBar", "setProgress", "(I)V",
                &[JValue::Int((point_size - 1).clamp(0, 511))])?;
            api::add_linear(env, &size_row, &size_slider, 0, -2, 1.0)?;
            api::add_linear_spaced(env, &view, &size_row, -1, -2, 0.0, api::dp(host, 8.0), 0)?;

            let bold_box = api::make_checkbox(env, host, "Bold", bold)?;
            let italic_box = api::make_checkbox(env, host, "Italic", italic)?;
            let underline_box = api::make_checkbox(env, host, "Underline", underline)?;
            let strikeout_box = api::make_checkbox(env, host, "Strikeout", strikeout)?;
            for pair in [(&bold_box, &italic_box), (&underline_box, &strikeout_box)] {
                let row = api::make_linear(env, host, false, false)?;
                for check in [pair.0, pair.1] {
                    api::add_linear(env, &row, check, 0, -2, 1.0)?;
                }
                api::add_wrapped(env, &view, &row)?;
            }

            let preview = api::make_label(env, host, "Sample Text", 14.0)?;
            api::set_content_description(env, &preview, "Font preview")?;
            let center = api::gravity(env, "CENTER");
            api::set_gravity(env, &preview, "android/widget/TextView", center)?;
            api::set_padding(env, &preview, api::dp(host, 8.0), api::dp(host, 12.0), api::dp(host, 8.0), api::dp(host, 12.0))?;
            api::add_wrapped(env, &view, &preview)?;

            let views = Arc::new(FontViews {
                family_spinner: global_ref(env, &family_spinner)?, size_field: global_ref(env, &size_field)?,
                size_slider: global_ref(env, &size_slider)?, bold: global_ref(env, &bold_box)?,
                italic: global_ref(env, &italic_box)?, underline: global_ref(env, &underline_box)?,
                strikeout: global_ref(env, &strikeout_box)?, preview: global_ref(env, &preview)?,
            });
            refresh_font_preview(env, host, &views, &family_values, point_size);
            let updating = Arc::new(AtomicBool::new(false));
            let families = Arc::new(family_values);
            let slider_cb = register_cb(host, bag, {
                let views = Arc::clone(&views);
                let updating = Arc::clone(&updating);
                let families = Arc::clone(&families);
                move |env, host, progress, _l, _d, _t| {
                    guard_if!(updating.load(Ordering::SeqCst));
                    updating.store(true, Ordering::SeqCst);
                    let _ = api::set_text(env, &views.size_field, &(progress + 1).to_string());
                    updating.store(false, Ordering::SeqCst);
                    refresh_font_preview(env, host, &views, &families, point_size);
                }
            });
            let slider_listener = api::listener_ui_seek(env, host, slider_cb)?;
            api::j_void!(env, &views.size_slider, "android/widget/SeekBar", "setOnSeekBarChangeListener", "(Landroid/widget/SeekBar$OnSeekBarChangeListener;)V",
                &[JValue::Object(&slider_listener)])?;
            let field_cb = register_cb(host, bag, {
                let views = Arc::clone(&views);
                let updating = Arc::clone(&updating);
                let families = Arc::clone(&families);
                move |env, host, _i, _l, _d, text| {
                    guard_if!(updating.load(Ordering::SeqCst));
                    if let Some(parsed) = parse_long_strict(&text.unwrap_or_default()) {
                        if (1..=512).contains(&parsed) {
                            updating.store(true, Ordering::SeqCst);
                            let _ = api::j_void!(env, &views.size_slider, "android/widget/ProgressBar", "setProgress", "(I)V",
                                &[JValue::Int(parsed as i32 - 1)]);
                            updating.store(false, Ordering::SeqCst);
                        }
                    }
                    refresh_font_preview(env, host, &views, &families, point_size);
                }
            });
            let watcher = api::listener_ui_text_watcher(env, host, field_cb, 0)?;
            api::j_void!(env, &views.size_field, "android/widget/TextView", "addTextChangedListener", "(Landroid/text/TextWatcher;)V",
                &[JValue::Object(&watcher)])?;
            let spinner_cb = register_cb(host, bag, preview_cb(&views, &families, point_size));
            let spinner_listener = api::listener_ui_item_selected(env, host, spinner_cb)?;
            api::j_void!(env, &views.family_spinner, "android/widget/AdapterView", "setOnItemSelectedListener", "(Landroid/widget/AdapterView$OnItemSelectedListener;)V",
                &[JValue::Object(&spinner_listener)])?;
            {
                let cb = register_cb(host, bag, preview_cb(&views, &families, point_size));
                let listener = api::listener_ui_checked(env, host, cb)?;
                for check in [&bold_box, &italic_box, &underline_box, &strikeout_box] {
                    let _ = api::j_void!(env, check, "android/widget/CompoundButton", "setOnCheckedChangeListener", "(Landroid/widget/CompoundButton$OnCheckedChangeListener;)V",
                        &[JValue::Object(&listener)]);
                }
            }
            builder_set_title(env, builder, "Select Font")?;
            builder_set_view(env, builder, &view)?;
            let submit = Arc::new(move |env: &mut JNIEnv, host: &HostRuntime, once: &Arc<AtomicBool>| {
                let count = families.len() as i32;
                let family_index = api::j_i32!(env, &views.family_spinner, "android/widget/AdapterView", "getSelectedItemPosition", "()I", &[])
                    .unwrap_or(0).clamp(0, (count - 1).max(0));
                let chosen_family = families.get(family_index as usize).cloned()
                    .unwrap_or_else(|| "sans-serif".to_string());
                let raw = api::get_text(env, &views.size_field);
                let chosen_size = parse_long_strict(&raw).filter(|v| (1..=512).contains(v)).map(|v| v as i32)
                    .unwrap_or(point_size);
                let mut flags = 0i32;
                for (check, bit) in [(&views.bold, 1), (&views.italic, 2), (&views.underline, 4), (&views.strikeout, 8),
                ] {
                    when!(call_bool(env, check, "android/widget/CompoundButton", "isChecked", "()Z"), flags |= bit;);
                }
                finish_once(host, request_id, once, 1, flags, chosen_size as i64, 0.0, Some(chosen_family));
            });
            add_ok_cancel(env, host, builder, request_id, once, bag, Some(submit))
        }, move |env, host, _dialog, _once, bag| {
            let field = support::lock_or_recover!(field_post).clone();
            if_some!(field = field, attach_done_submit(env, host, &field, _dialog, bag););
        })
}

// ---- Progress dialogs ------------------------------------------------------

fn progress_fraction(min: i64, max: i64, value: i64) -> f64 {
    if max > min {
        let span = max as f64 - min as f64;
        guard_if!(!(span > 0.0) || !span.is_finite(), if value >= max { 1.0 } else { 0.0 });
        ((value as f64 - min as f64) / span).clamp(0.0, 1.0)
    } else if value >= max {
        1.0
    } else {
        0.0
    }
}

fn mark_progress_cancelled(env: &mut JNIEnv, host: &HostRuntime, id: u64) {
    let should_notify = {
        let mut progress = support::lock_or_recover!(host.ui_state.progress_dialogs);
        match progress.get_mut(&id) {
            Some(entry) if entry.cancelable && !entry.closed => {
                entry.cancelled = true;
                if !entry.cancel_notified {
                    entry.cancel_notified = true;
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    };
    if should_notify {
        host.shared.mark_progress_cancelled(id);
        let _ = env;
    }
}

pub(super) fn open_progress(host: &HostRuntime, id: u64, title: &str, label: &str, min: i64, max: i64, cancelable: bool,
) -> Result<bool, String> {
    let title = title.to_string();
    let label = label.to_string();
    host.call_ui(move |env, host| {
        guard_if!(id == 0 || !can_show(env, host), Ok(false));
        // Close any existing duplicate id first.
        if support::lock_or_recover!(host.ui_state.progress_dialogs).contains_key(&id) {
            cancel_pending_progress(host, id);
            let old = support::lock_or_recover!(host.ui_state.progress_dialogs).remove(&id);
            if_some!(old = old, let _ = api::j_void!(env, &old.dialog, "android/app/Dialog", "dismiss", "()V", &[]););
        }
        let view = dialog_column(env, host)?;
        let label_view = api::make_label(env, host, &label, 14.0)?;
        api::add_wrapped(env, &view, &label_view)?;
        let style_attr = jget_static!(env, "android/R$attr", "progressBarStyleHorizontal", "I").and_then(ret_int)?;
        let bar = jnew!(env, "android/widget/ProgressBar",
            "(Landroid/content/Context;Landroid/util/AttributeSet;I)V", &[JValue::Object(host.activity.as_obj()), JValue::Object(&JObject::null()), JValue::Int(style_attr), ])?;
        api::set_content_description(env, &bar, "Progress")?;
        api::j_void!(env, &bar, "android/widget/ProgressBar", "setMax", "(I)V", &[JValue::Int(1000)])?;
        let initial_progress = (progress_fraction(min, max, min) * 1000.0).round() as i32;
        api::j_void!(env, &bar, "android/widget/ProgressBar", "setProgress", "(I)V",
            &[JValue::Int(initial_progress.clamp(0, 1000))])?;
        let bar_space = api::dp(host, 12.0);
        api::add_linear_spaced(env, &view, &bar, -1, bar_space, 0.0, bar_space, 0)?;
        let builder = new_builder(env, host)?;
        when!(!title.is_empty(), builder_set_title(env, &builder, &title)?;);
        builder_set_view(env, &builder, &view)?;
        let bag = new_bag();
        let mut bag_guard = CallbackBagGuard::new(host, Arc::clone(&bag));
        if cancelable {
            let cancel_cb = register_cb(host, &bag, move |env, host, _i, _l, _d, _t| {
                mark_progress_cancelled(env, host, id);
            });
            builder_set_button(env, &builder, false, "Cancel", cancel_cb, host)?;
        }
        let dialog = builder_create(env, &builder)?;
        let dialog_global = global_ref(env, &dialog)?;
        let bar_global = global_ref(env, &bar)?;
        let label_global = global_ref(env, &label_view)?;
        api::j_void!(env, &dialog, "android/app/Dialog", "setCancelable", "(Z)V", &[JValue::Bool(bool_arg(cancelable))])?;
        api::j_void!(env, &dialog, "android/app/Dialog", "setCanceledOnTouchOutside", "(Z)V", &[JValue::Bool(0)])?;
        let key = new_dialog_key();
        let cancel_listener_cb = register_cb(host, &bag, move |env, host, _i, _l, _d, _t| {
            mark_progress_cancelled(env, host, id);
        });
        let cancel_listener = api::listener_dialog_cancel(env, host, cancel_listener_cb)?;
        api::j_void!(env, &dialog, "android/app/Dialog", "setOnCancelListener", "(Landroid/content/DialogInterface$OnCancelListener;)V",
            &[JValue::Object(&cancel_listener)])?;
        let dismiss_cb = register_cb(host, &bag, {
            let bag = Arc::clone(&bag);
            move |env, host, _i, _l, _d, _t| {
                let closed = support::lock_or_recover!(host.ui_state.progress_dialogs).get(&id)
                    .map(|entry| entry.closed).unwrap_or(true);
                when!(!closed, mark_progress_cancelled(env, host, id););
                if let Some(pending) = support::lock_or_recover!(host.ui_state.progress_pending).remove(&id)
                {
                    let mut pending_state = pending.lock().unwrap_or_else(|e| e.into_inner());
                    pending_state.cancelled = true;
                    pending_state.scheduled = false;
                }
                support::lock_or_recover!(host.ui_state.active_dialogs).remove(&key);
                cleanup_bag(host, &bag);
            }
        });
        let dismiss_listener = api::listener_dialog_dismiss(env, host, dismiss_cb)?;
        api::j_void!(env, &dialog, "android/app/Dialog", "setOnDismissListener", "(Landroid/content/DialogInterface$OnDismissListener;)V",
            &[JValue::Object(&dismiss_listener)])?;
        support::lock_or_recover!(host.ui_state.progress_dialogs).insert(id, ProgressUiState {
                    dialog: dialog_global.clone(), bar: bar_global, label: label_global, min, max, cancelable,
                    cancelled: false, cancel_notified: false, closed: false,
                });
        support::lock_or_recover!(host.ui_state.active_dialogs).insert(key, dialog_global.clone());
        if api::j_void!(env, &dialog, "android/app/Dialog", "show", "()V", &[]).is_err() {
            support::lock_or_recover!(host.ui_state.progress_dialogs).remove(&id);
            support::lock_or_recover!(host.ui_state.active_dialogs).remove(&key);
            cleanup_bag(host, &bag);
            bag_guard.disarm();
            return Ok(false);
        }
        bag_guard.disarm();
        Ok(true)
    })
}

fn apply_progress_value_ui(env: &mut JNIEnv, host: &HostRuntime, id: u64, value: i64, label: &str) {
    let snapshot = {
        let progress = support::lock_or_recover!(host.ui_state.progress_dialogs);
        progress.get(&id).map(|entry| (entry.bar.clone(), entry.label.clone(), entry.min, entry.max))
    };
    guard_some!((bar, label_view, min, max) = snapshot);
    let clamped = if min <= max { value.max(min).min(max) } else { value };
    let progress = (progress_fraction(min, max, clamped) * 1000.0).round() as i32;
    let bounded = progress.clamp(0, 1000);
    let current = api::j_i32!(env, &bar, "android/widget/ProgressBar", "getProgress", "()I", &[]).unwrap_or(-1);
    if current != bounded {
        let _ = api::j_void!(env, &bar, "android/widget/ProgressBar", "setProgress", "(I)V", &[JValue::Int(bounded)]);
    }
    if !label.is_empty() {
        let current_label = api::get_text(env, &label_view);
        when!(current_label != label, let _ = api::set_text(env, &label_view, label););
    }
}

pub(super) fn set_progress_value(host: &HostRuntime, id: u64, value: i64, label: &str) {
    let active = support::lock_or_recover!(host.ui_state.progress_dialogs).get(&id).is_some_and(|entry| !entry.closed);
    if !active {
        cancel_pending_progress(host, id);
        return;
    }
    let pending = {
        let mut map = support::lock_or_recover!(host.ui_state.progress_pending);
        let entry = map.entry(id).or_insert_with(|| {
            Arc::new(Mutex::new(ProgressPending {
                value: 0, label: String::new(), value_dirty: false, label_dirty: false, has_applied: false,
                last_value: 0, last_label: String::new(), scheduled: false, cancelled: false,
            }))
        });
        Arc::clone(entry)
    };
    let schedule = {
        let mut state = pending.lock().unwrap_or_else(|e| e.into_inner());
        if state.cancelled {
            false
        } else {
            state.value = value;
            state.value_dirty = true;
            if !label.is_empty() {
                state.label = label.to_string();
                state.label_dirty = true;
            }
            if state.scheduled {
                false
            } else {
                state.scheduled = true;
                true
            }
        }
    };
    if schedule {
        let pending_clone = Arc::clone(&pending);
        let _ = host.post_ui(move |env, host| {
            drain_progress_update(env, host, id, &pending_clone);
            Ok(())
        });
    }
}

fn drain_progress_update(env: &mut JNIEnv, host: &HostRuntime, id: u64, pending: &Arc<Mutex<ProgressPending>>) {
    let active = support::lock_or_recover!(host.ui_state.progress_dialogs).get(&id).is_some_and(|entry| !entry.closed);
    if !active {
        {
            let mut state = pending.lock().unwrap_or_else(|e| e.into_inner());
            state.cancelled = true;
            state.scheduled = false;
        }
        let mut map = support::lock_or_recover!(host.ui_state.progress_pending);
        if map.get(&id).is_some_and(|existing| Arc::ptr_eq(existing, pending))
        {
            map.remove(&id);
        }
        return;
    }
    let (should_apply, value, label, reschedule) = {
        let mut state = pending.lock().unwrap_or_else(|e| e.into_inner());
        if state.cancelled {
            state.scheduled = false;
            return;
        }
        let value = state.value;
        let label = state.label.clone();
        state.value_dirty = false;
        state.label_dirty = false;
        let should_apply = !state.has_applied || state.last_value != value || state.last_label != label;
        if should_apply {
            state.has_applied = true;
            state.last_value = value;
            state.last_label = label.clone();
        }
        let reschedule = state.value_dirty || state.label_dirty;
        when!(!reschedule, state.scheduled = false;);
        (should_apply, value, label, reschedule)
    };
    when!(should_apply, apply_progress_value_ui(env, host, id, value, &label););
    if reschedule {
        let pending_clone = Arc::clone(pending);
        let _ = host.post_ui_delayed(16, move |env, host| {
            drain_progress_update(env, host, id, &pending_clone);
            Ok(())
        });
    }
}

pub(super) fn close_progress(host: &HostRuntime, id: u64) -> Result<bool, String> {
    // Cancel any pending coalesced update first.
    cancel_pending_progress(host, id);
    host.call_ui(move |env, host| {
        let entry = support::lock_or_recover!(host.ui_state.progress_dialogs).remove(&id);
        guard_some_ret!(mut entry = entry, Ok(false));
        let was_cancelled = entry.cancelled;
        entry.closed = true;
        let _ = api::j_void!(env, &entry.dialog, "android/app/Dialog", "dismiss", "()V", &[]);
        Ok(was_cancelled)
    })
}

pub(super) fn teardown_progress(host: &HostRuntime) {
    {
        let mut pending = support::lock_or_recover!(host.ui_state.progress_pending);
        for (_, p) in pending.drain() {
            let mut state = p.lock().unwrap_or_else(|e| e.into_inner());
            state.cancelled = true;
            state.scheduled = false;
        }
    }
    let pending_close: Vec<GlobalRef> = {
        let mut progress = support::lock_or_recover!(host.ui_state.progress_dialogs);
        progress.drain().map(|(_, mut entry)| {
                entry.closed = true;
                entry.dialog
            }).collect()
    };
    if !pending_close.is_empty() {
        let _ = host.post_ui(move |env, _host| {
            for dialog in pending_close {
                let _ = api::j_void!(env, &dialog, "android/app/Dialog", "dismiss", "()V", &[]);
            }
            Ok(())
        });
    }
}

pub(super) fn cancel_pending_progress(host: &HostRuntime, id: u64) {
    let mut map = support::lock_or_recover!(host.ui_state.progress_pending);
    if let Some(pending) = map.remove(&id) {
        let mut state = pending.lock().unwrap_or_else(|e| e.into_inner());
        state.cancelled = true;
    }
}
