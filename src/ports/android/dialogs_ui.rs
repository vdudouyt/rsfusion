//! Rust-side native Android dialog builders (AlertDialogs, colour/font pickers
//! and modeless progress dialogs). All UI construction and interaction logic
//! lives here; Java only supplies generic listener adapters and UI callbacks.

use super::android_api as api;
use super::bridge::{DialogResponse, HostRuntime};
use super::jni_support::*;
use super::runtime::{ProgressPending, ProgressUiState};
use super::theme;
use jni::objects::{GlobalRef, JObject, JValue};
use jni::JNIEnv;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

static NEXT_DIALOG_KEY: AtomicU64 = AtomicU64::new(1);

fn dp(host: &HostRuntime, value: f32) -> i32 {
    (value * host.density).round() as i32
}

fn new_dialog_key() -> u64 {
    NEXT_DIALOG_KEY.fetch_add(1, Ordering::SeqCst).max(1)
}

fn jobj_str<'local>(env: &mut JNIEnv<'local>, text: &str) -> Result<JObject<'local>, String> {
    Ok(jstring(env, text)?.into())
}

fn call_bool(env: &mut JNIEnv, obj: &JObject<'_>, class: &'static str, name: &'static str, sig: &'static str) -> bool {
    api::call_bool(env, obj, class, name, sig, &[]).unwrap_or(false)
}

fn can_show(env: &mut JNIEnv, host: &HostRuntime) -> bool {
    if host.shared.is_quit_requested() {
        return false;
    }
    let activity = host.activity.as_obj();
    if call_bool(env, activity, "android/app/Activity", "isFinishing", "()Z") {
        return false;
    }
    if call_bool(env, activity, "android/app/Activity", "isDestroyed", "()Z") {
        return false;
    }
    true
}

fn finish_once(
    host: &HostRuntime,
    request_id: u64,
    once: &Arc<AtomicBool>,
    code: i32,
    int_arg: i32,
    long_arg: i64,
    double_arg: f64,
    text: Option<String>,
) {
    if once.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = host.shared.complete_dialog_request(
        request_id,
        DialogResponse {
            code,
            int_arg,
            long_arg,
            double_arg,
            text,
        },
    );
}

type CallbackBag = Arc<Mutex<Vec<u64>>>;

fn new_bag() -> CallbackBag {
    Arc::new(Mutex::new(Vec::new()))
}

fn register_cb<F>(host: &HostRuntime, bag: &CallbackBag, f: F) -> u64
where
    F: Fn(&mut JNIEnv, &HostRuntime, i32, i64, f64, Option<String>) + Send + Sync + 'static,
{
    let id = host.register_callback(f);
    bag.lock().unwrap_or_else(|e| e.into_inner()).push(id);
    id
}

fn cleanup_bag(host: &HostRuntime, bag: &CallbackBag) {
    let ids: Vec<u64> = {
        let mut guard = bag.lock().unwrap_or_else(|e| e.into_inner());
        guard.drain(..).collect()
    };
    for id in ids {
        host.unregister_callback(id);
    }
}

struct CallbackBagGuard<'a> {
    host: &'a HostRuntime,
    bag: CallbackBag,
    armed: bool,
}

impl<'a> CallbackBagGuard<'a> {
    fn new(host: &'a HostRuntime, bag: CallbackBag) -> Self {
        Self {
            host,
            bag,
            armed: true,
        }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for CallbackBagGuard<'_> {
    fn drop(&mut self) {
        if self.armed {
            cleanup_bag(self.host, &self.bag);
        }
    }
}

fn new_builder<'local>(env: &mut JNIEnv<'local>, host: &HostRuntime) -> Result<JObject<'local>, String> {
    new_object(
        env,
        "android/app/AlertDialog$Builder",
        "(Landroid/content/Context;)V",
        &[JValue::Object(host.activity.as_obj())],
    )
}

fn builder_set_title(env: &mut JNIEnv, builder: &JObject<'_>, title: &str) -> Result<(), String> {
    let value = jobj_str(env, title)?;
    api::call_ignore(
        env,
        builder,
        "android/app/AlertDialog$Builder",
        "setTitle",
        "(Ljava/lang/CharSequence;)Landroid/app/AlertDialog$Builder;",
        &[JValue::Object(&value)],
    )
}

fn builder_set_message(env: &mut JNIEnv, builder: &JObject<'_>, message: &str) -> Result<(), String> {
    let value = jobj_str(env, message)?;
    api::call_ignore(
        env,
        builder,
        "android/app/AlertDialog$Builder",
        "setMessage",
        "(Ljava/lang/CharSequence;)Landroid/app/AlertDialog$Builder;",
        &[JValue::Object(&value)],
    )
}

fn builder_set_view(env: &mut JNIEnv, builder: &JObject<'_>, view: &JObject<'_>) -> Result<(), String> {
    api::call_ignore(
        env,
        builder,
        "android/app/AlertDialog$Builder",
        "setView",
        "(Landroid/view/View;)Landroid/app/AlertDialog$Builder;",
        &[JValue::Object(view)],
    )
}

fn builder_set_icon(env: &mut JNIEnv, builder: &JObject<'_>, icon_res: i32) -> Result<(), String> {
    api::call_ignore(
        env,
        builder,
        "android/app/AlertDialog$Builder",
        "setIcon",
        "(I)Landroid/app/AlertDialog$Builder;",
        &[JValue::Int(icon_res)],
    )
}

fn builder_set_button(
    env: &mut JNIEnv,
    builder: &JObject<'_>,
    positive: bool,
    text: &str,
    callback_id: u64,
    host: &HostRuntime,
) -> Result<(), String> {
    let label = jobj_str(env, text)?;
    let listener = api::listener_dialog_click(env, host, callback_id)?;
    let method = if positive {
        "setPositiveButton"
    } else {
        "setNegativeButton"
    };
    api::call_ignore(
        env,
        builder,
        "android/app/AlertDialog$Builder",
        method,
        "(Ljava/lang/CharSequence;Landroid/content/DialogInterface$OnClickListener;)Landroid/app/AlertDialog$Builder;",
        &[JValue::Object(&label), JValue::Object(&listener)],
    )
}

fn builder_create<'local>(
    env: &mut JNIEnv<'local>,
    builder: &JObject<'_>,
) -> Result<JObject<'local>, String> {
    ret_object(call_method(
        env,
        builder,
        "android/app/AlertDialog$Builder",
        "create",
        "()Landroid/app/AlertDialog;",
        &[],
    )?)
}

fn show_alert(
    env: &mut JNIEnv,
    host: &HostRuntime,
    dialog: &GlobalRef,
    request_id: u64,
    once: &Arc<AtomicBool>,
    bag: &CallbackBag,
) -> Result<(), String> {
    let _ = api::call_void(
        env,
        dialog,
        "android/app/Dialog",
        "setCanceledOnTouchOutside",
        "(Z)V",
        &[JValue::Bool(0)],
    );
    let key = new_dialog_key();
    let cancel_cb = register_cb(host, bag, {
        let once = Arc::clone(once);
        move |_env, host, _i, _l, _d, _t| {
            finish_once(host, request_id, &once, 0, 0, 0, 0.0, None);
        }
    });
    let cancel_listener = api::listener_dialog_cancel(env, host, cancel_cb)?;
    api::call_void(
        env,
        dialog,
        "android/app/Dialog",
        "setOnCancelListener",
        "(Landroid/content/DialogInterface$OnCancelListener;)V",
        &[JValue::Object(&cancel_listener)],
    )?;
    let dismiss_cb = register_cb(host, bag, {
        let once = Arc::clone(once);
        let bag = Arc::clone(bag);
        move |_env, host, _i, _l, _d, _t| {
            host.ui_state
                .active_dialogs
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&key);
            finish_once(host, request_id, &once, 0, 0, 0, 0.0, None);
            cleanup_bag(host, &bag);
        }
    });
    let dismiss_listener = api::listener_dialog_dismiss(env, host, dismiss_cb)?;
    api::call_void(
        env,
        dialog,
        "android/app/Dialog",
        "setOnDismissListener",
        "(Landroid/content/DialogInterface$OnDismissListener;)V",
        &[JValue::Object(&dismiss_listener)],
    )?;
    host.ui_state
        .active_dialogs
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(key, dialog.clone());
    if let Err(err) = api::call_void(env, dialog, "android/app/Dialog", "show", "()V", &[]) {
        host.ui_state
            .active_dialogs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&key);
        cleanup_bag(host, bag);
        finish_once(host, request_id, once, 0, 0, 0, 0.0, None);
        return Err(format!("AlertDialog show failed: {err}"));
    }
    Ok(())
}

fn make_label<'local>(
    env: &mut JNIEnv<'local>,
    host: &HostRuntime,
    text: &str,
    size_sp: f32,
) -> Result<JObject<'local>, String> {
    let view = api::new_view(env, "android/widget/TextView", host)?;
    api::set_text(env, &view, text)?;
    api::set_text_color(env, &view, host.android_theme.foreground)?;
    api::call_void(
        env,
        &view,
        "android/widget/TextView",
        "setTextSize",
        "(IF)V",
        &[
            JValue::Int(0),
            JValue::Float(host.android_theme.resolved_text_size_px(size_sp)),
        ],
    )?;
    Ok(view)
}

fn dialog_column<'local>(env: &mut JNIEnv<'local>, host: &HostRuntime) -> Result<JObject<'local>, String> {
    let layout = api::new_view(env, "android/widget/LinearLayout", host)?;
    api::call_void(env, &layout, "android/widget/LinearLayout", "setOrientation", "(I)V", &[JValue::Int(1)])?;
    let pad = dp(host, 16.0);
    let pad_v = dp(host, 8.0);
    api::set_padding(env, &layout, pad, pad_v, pad, pad_v)?;
    Ok(layout)
}

fn wrap_params<'local>(env: &mut JNIEnv<'local>) -> Result<JObject<'local>, String> {
    new_object(
        env,
        "android/widget/LinearLayout$LayoutParams",
        "(II)V",
        &[JValue::Int(-1), JValue::Int(-2)],
    )
}

fn utf16_len(text: &str) -> i32 {
    text.encode_utf16().count().min(i32::MAX as usize) as i32
}

fn make_edit<'local>(
    env: &mut JNIEnv<'local>,
    host: &HostRuntime,
    initial: &str,
    input_type: i32,
) -> Result<JObject<'local>, String> {
    let field = api::new_view(env, "android/widget/EditText", host)?;
    api::call_void(env, &field, "android/widget/TextView", "setSingleLine", "(Z)V", &[JValue::Bool(1)])?;
    api::call_void(env, &field, "android/widget/TextView", "setInputType", "(I)V", &[JValue::Int(input_type)])?;
    api::call_void(env, &field, "android/widget/TextView", "setImeOptions", "(I)V", &[JValue::Int(6)])?;
    api::set_text_color(env, &field, host.android_theme.foreground)?;
    api::call_void(env, &field, "android/widget/TextView", "setHintTextColor", "(I)V", &[JValue::Int(host.android_theme.muted_foreground)])?;
    api::set_text(env, &field, initial)?;
    api::call_void(
        env,
        &field,
        "android/widget/EditText",
        "setSelection",
        "(I)V",
        &[JValue::Int(utf16_len(initial))],
    )?;
    Ok(field)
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

fn attach_done_submit(env: &mut JNIEnv, host: &HostRuntime, field: &JObject<'_>, dialog: &GlobalRef, bag: &CallbackBag) {
    let dialog = dialog.clone();
    let callback_id = register_cb(host, bag, move |env, _host, _i, _l, _d, _t| {
        if let Ok(button) = api::call_obj(
            env,
            &dialog,
            "android/app/AlertDialog",
            "getButton",
            "(I)Landroid/widget/Button;",
            &[JValue::Int(-1)],
        ) {
            if !button.is_null() && call_bool(env, &button, "android/view/View", "isEnabled", "()Z") {
                let _ = api::call_ignore(env, &button, "android/view/View", "performClick", "()Z", &[]);
            }
        }
    });
    if let Ok(listener) = api::listener_ui_editor_done(env, host, callback_id) {
        let _ = api::call_void(
            env,
            field,
            "android/widget/TextView",
            "setOnEditorActionListener",
            "(Landroid/widget/TextView$OnEditorActionListener;)V",
            &[JValue::Object(&listener)],
        );
    }
}

fn focus_input(env: &mut JNIEnv, host: &HostRuntime, field: &JObject<'_>, show_keyboard: bool, bag: &CallbackBag) {
    let _ = api::call_ignore(env, field, "android/view/View", "requestFocus", "()Z", &[]);
    if show_keyboard {
        if let Ok(field_global) = global_ref(env, field) {
            let callback_id = register_cb(host, bag, move |env, host, _i, _l, _d, _t| {
                api::show_soft_keyboard(env, host, &field_global);
            });
            if let Ok(runnable) = api::listener_runnable(env, host, callback_id) {
                let _ = api::call_ignore(
                    env,
                    field,
                    "android/view/View",
                    "post",
                    "(Ljava/lang/Runnable;)Z",
                    &[JValue::Object(&runnable)],
                );
            }
        }
    }
}

fn add_ok_cancel(
    env: &mut JNIEnv,
    host: &HostRuntime,
    builder: &JObject<'_>,
    request_id: u64,
    once: &Arc<AtomicBool>,
    bag: &CallbackBag,
    ok_action: Option<Arc<dyn Fn(&mut JNIEnv, &HostRuntime, &Arc<AtomicBool>) + Send + Sync>>,
) -> Result<(), String> {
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

// ---- Message / confirm / input dialogs ------------------------------------

pub(super) fn show_msgbox(
    host: &HostRuntime,
    request_id: u64,
    kind: i32,
    title: &str,
    message: &str,
) -> Result<(), String> {
    let title = title.to_string();
    let message = message.to_string();
    host.call_ui(move |env, host| {
        let once = Arc::new(AtomicBool::new(false));
        if !can_show(env, host) {
            finish_once(host, request_id, &once, 0, 0, 0, 0.0, None);
            return Ok(());
        }
        let builder = new_builder(env, host)?;
        if !title.is_empty() {
            builder_set_title(env, &builder, &title)?;
        }
        builder_set_message(env, &builder, &message)?;
        let icon_name = if kind == 0 { "ic_dialog_info" } else { "ic_dialog_alert" };
        if let Ok(icon) = get_static_field(env, "android/R$drawable", icon_name, "I").and_then(ret_int) {
            let _ = builder_set_icon(env, &builder, icon);
        }
        let bag = new_bag();
        let mut bag_guard = CallbackBagGuard::new(host, Arc::clone(&bag));
        let ok_cb = register_cb(host, &bag, {
            let once = Arc::clone(&once);
            move |_env, host, _i, _l, _d, _t| {
                finish_once(host, request_id, &once, 1, 0, 0, 0.0, None);
            }
        });
        builder_set_button(env, &builder, true, "OK", ok_cb, host)?;
        let dialog = builder_create(env, &builder)?;
        let global = global_ref(env, &dialog)?;
        let result = show_alert(env, host, &global, request_id, &once, &bag);
        if result.is_ok() {
            bag_guard.disarm();
        }
        result
    })
}

pub(super) fn show_confirm(
    host: &HostRuntime,
    request_id: u64,
    title: &str,
    message: &str,
) -> Result<(), String> {
    let title = title.to_string();
    let message = message.to_string();
    host.call_ui(move |env, host| {
        let once = Arc::new(AtomicBool::new(false));
        if !can_show(env, host) {
            finish_once(host, request_id, &once, 0, 0, 0, 0.0, None);
            return Ok(());
        }
        let builder = new_builder(env, host)?;
        builder_set_title(env, &builder, &title)?;
        builder_set_message(env, &builder, &message)?;
        let bag = new_bag();
        let mut bag_guard = CallbackBagGuard::new(host, Arc::clone(&bag));
        add_ok_cancel(env, host, &builder, request_id, &once, &bag, None)?;
        let dialog = builder_create(env, &builder)?;
        let global = global_ref(env, &dialog)?;
        let result = show_alert(env, host, &global, request_id, &once, &bag);
        if result.is_ok() {
            bag_guard.disarm();
        }
        result
    })
}

pub(super) fn show_input_text(
    host: &HostRuntime,
    request_id: u64,
    title: &str,
    label: &str,
    initial: &str,
    password: bool,
) -> Result<(), String> {
    let title = title.to_string();
    let label = label.to_string();
    let initial = initial.to_string();
    host.call_ui(move |env, host| {
        let once = Arc::new(AtomicBool::new(false));
        if !can_show(env, host) {
            finish_once(host, request_id, &once, 0, 0, 0, 0.0, None);
            return Ok(());
        }
        let view = dialog_column(env, host)?;
        if !label.is_empty() {
            let lbl = make_label(env, host, &label, 14.0)?;
            let params = wrap_params(env)?;
            api::add_view(env, &view, &lbl, Some(&params))?;
        }
        let input_type = (if password { 0x1 | 0x80 } else { 0x1 }) | 0x80000;
        let field = make_edit(env, host, &initial, input_type)?;
        if password {
            if let Ok(method) = call_static_method(
                env,
                "android/text/method/PasswordTransformationMethod",
                "getInstance",
                "()Landroid/text/method/PasswordTransformationMethod;",
                &[],
            )
            .and_then(ret_object)
            {
                let _ = api::call_void(
                    env,
                    &field,
                    "android/widget/TextView",
                    "setTransformationMethod",
                    "(Landroid/text/method/TransformationMethod;)V",
                    &[JValue::Object(&method)],
                );
            }
        }
        let params = wrap_params(env)?;
        api::add_view(env, &view, &field, Some(&params))?;
        let builder = new_builder(env, host)?;
        builder_set_title(env, &builder, &title)?;
        builder_set_view(env, &builder, &view)?;
        let bag = new_bag();
        let mut bag_guard = CallbackBagGuard::new(host, Arc::clone(&bag));
        let field_global = global_ref(env, &field)?;
        let submit = Arc::new(move |env: &mut JNIEnv, host: &HostRuntime, once: &Arc<AtomicBool>| {
            let text = api::get_text(env, &field_global);
            finish_once(host, request_id, once, 1, 0, 0, 0.0, Some(text));
        });
        add_ok_cancel(env, host, &builder, request_id, &once, &bag, Some(submit))?;
        set_field_description(env, &field, &label, &title);
        let dialog = builder_create(env, &builder)?;
        let dialog_global = global_ref(env, &dialog)?;
        show_alert(env, host, &dialog_global, request_id, &once, &bag)?;
        bag_guard.disarm();
        if !once.load(Ordering::SeqCst) {
            attach_done_submit(env, host, &field, &dialog_global, &bag);
            focus_input(env, host, &field, true, &bag);
        }
        Ok(())
    })
}

fn parse_long_strict(text: &str) -> Option<i64> {
    let cleaned = text.trim().replace('\u{a0}', "");
    if cleaned.is_empty() {
        return None;
    }
    let digits = cleaned
        .strip_prefix('+')
        .or_else(|| cleaned.strip_prefix('-'))
        .unwrap_or(&cleaned);
    if digits.is_empty() {
        return None;
    }
    let mut cleaned_value = cleaned.clone();
    if digits.contains(',') {
        let mut groups = digits.split(',');
        let first = groups.next()?;
        if first.is_empty() || first.len() > 3 || !first.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        for group in groups {
            if group.len() != 3 || !group.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
        }
        cleaned_value = cleaned.replace(',', "");
    }
    cleaned_value.parse::<i64>().ok()
}

fn parse_double_text(text: &str) -> Option<f64> {
    let cleaned = text.trim().replace('\u{a0}', "");
    if let Ok(value) = cleaned.parse::<f64>() {
        if value.is_finite() {
            return Some(value);
        }
    }
    if let Ok(value) = cleaned.replace(',', ".").parse::<f64>() {
        if value.is_finite() {
            return Some(value);
        }
    }
    None
}

fn clamp_long(value: i64, min: i64, max: i64) -> i64 {
    if min <= max {
        value.max(min).min(max)
    } else {
        value
    }
}

fn clamp_double(value: f64, min: f64, max: f64) -> f64 {
    if min.is_finite() && max.is_finite() && min <= max {
        value.max(min).min(max)
    } else {
        value
    }
}

fn format_double_fixed(value: f64, decimals: i32) -> String {
    format!("{:.*}", decimals.clamp(0, 20) as usize, value)
}

pub(super) fn show_input_int(
    host: &HostRuntime,
    request_id: u64,
    title: &str,
    label: &str,
    initial: i64,
    min: i64,
    max: i64,
) -> Result<(), String> {
    let title = title.to_string();
    let label = label.to_string();
    host.call_ui(move |env, host| {
        let once = Arc::new(AtomicBool::new(false));
        if !can_show(env, host) {
            finish_once(host, request_id, &once, 0, 0, 0, 0.0, None);
            return Ok(());
        }
        let view = dialog_column(env, host)?;
        if !label.is_empty() {
            let lbl = make_label(env, host, &label, 14.0)?;
            let params = wrap_params(env)?;
            api::add_view(env, &view, &lbl, Some(&params))?;
        }
        let field = make_edit(env, host, &initial.to_string(), 0x2 | 0x1000)?;
        let params = wrap_params(env)?;
        api::add_view(env, &view, &field, Some(&params))?;
        let builder = new_builder(env, host)?;
        builder_set_title(env, &builder, &title)?;
        builder_set_view(env, &builder, &view)?;
        let bag = new_bag();
        let mut bag_guard = CallbackBagGuard::new(host, Arc::clone(&bag));
        let field_global = global_ref(env, &field)?;
        let submit = Arc::new(move |env: &mut JNIEnv, host: &HostRuntime, once: &Arc<AtomicBool>| {
            let raw = api::get_text(env, &field_global);
            let parsed = parse_long_strict(&raw).unwrap_or(initial);
            let value = clamp_long(parsed, min, max);
            finish_once(host, request_id, once, 1, 0, value, 0.0, None);
        });
        add_ok_cancel(env, host, &builder, request_id, &once, &bag, Some(submit))?;
        set_field_description(env, &field, &label, &title);
        let dialog = builder_create(env, &builder)?;
        let dialog_global = global_ref(env, &dialog)?;
        show_alert(env, host, &dialog_global, request_id, &once, &bag)?;
        bag_guard.disarm();
        if !once.load(Ordering::SeqCst) {
            attach_done_submit(env, host, &field, &dialog_global, &bag);
            focus_input(env, host, &field, true, &bag);
        }
        Ok(())
    })
}

pub(super) fn show_input_double(
    host: &HostRuntime,
    request_id: u64,
    title: &str,
    label: &str,
    initial: f64,
    min: f64,
    max: f64,
    decimals: i32,
) -> Result<(), String> {
    let title = title.to_string();
    let label = label.to_string();
    host.call_ui(move |env, host| {
        let once = Arc::new(AtomicBool::new(false));
        if !can_show(env, host) {
            finish_once(host, request_id, &once, 0, 0, 0, 0.0, None);
            return Ok(());
        }
        let view = dialog_column(env, host)?;
        if !label.is_empty() {
            let lbl = make_label(env, host, &label, 14.0)?;
            let params = wrap_params(env)?;
            api::add_view(env, &view, &lbl, Some(&params))?;
        }
        let initial_text = format_double_fixed(initial, decimals);
        let field = make_edit(env, host, &initial_text, 0x2 | 0x2000 | 0x1000)?;
        let params = wrap_params(env)?;
        api::add_view(env, &view, &field, Some(&params))?;
        let builder = new_builder(env, host)?;
        builder_set_title(env, &builder, &title)?;
        builder_set_view(env, &builder, &view)?;
        let bag = new_bag();
        let mut bag_guard = CallbackBagGuard::new(host, Arc::clone(&bag));
        let field_global = global_ref(env, &field)?;
        let submit = Arc::new(move |env: &mut JNIEnv, host: &HostRuntime, once: &Arc<AtomicBool>| {
            let raw = api::get_text(env, &field_global);
            let mut value = parse_double_text(&raw).unwrap_or(initial);
            if !value.is_finite() {
                value = initial;
            }
            let value = clamp_double(value, min, max);
            finish_once(host, request_id, once, 1, 0, 0, value, None);
        });
        add_ok_cancel(env, host, &builder, request_id, &once, &bag, Some(submit))?;
        set_field_description(env, &field, &label, &title);
        let dialog = builder_create(env, &builder)?;
        let dialog_global = global_ref(env, &dialog)?;
        show_alert(env, host, &dialog_global, request_id, &once, &bag)?;
        bag_guard.disarm();
        if !once.load(Ordering::SeqCst) {
            attach_done_submit(env, host, &field, &dialog_global, &bag);
            focus_input(env, host, &field, true, &bag);
        }
        Ok(())
    })
}

fn selectable_item_resource_id(env: &mut JNIEnv, host: &HostRuntime) -> Option<i32> {
    let theme_obj = api::call_obj(
        env,
        host.activity.as_obj(),
        "android/view/ContextThemeWrapper",
        "getTheme",
        "()Landroid/content/res/Resources$Theme;",
        &[],
    )
    .ok()?;
    let attr = get_static_field(env, "android/R$attr", "selectableItemBackground", "I")
        .and_then(ret_int)
        .ok()?;
    let tv = new_object(env, "android/util/TypedValue", "()V", &[]).ok()?;
    let resolved = api::call_bool(
        env,
        &theme_obj,
        "android/content/res/Resources$Theme",
        "resolveAttribute",
        "(ILandroid/util/TypedValue;Z)Z",
        &[JValue::Int(attr), JValue::Object(&tv), JValue::Bool(1)],
    )
    .ok()?;
    if !resolved {
        return None;
    }
    let resource_id = ret_int(get_field(env, &tv, "android/util/TypedValue", "resourceId", "I").ok()?).ok()?;
    (resource_id != 0).then_some(resource_id)
}

pub(super) fn show_input_item(
    host: &HostRuntime,
    request_id: u64,
    title: &str,
    label: &str,
    items: &[String],
    current: i32,
    editable: bool,
) -> Result<(), String> {
    let title = title.to_string();
    let label = label.to_string();
    let items = items.to_vec();
    host.call_ui(move |env, host| {
        let once = Arc::new(AtomicBool::new(false));
        if !can_show(env, host) || items.is_empty() {
            finish_once(host, request_id, &once, 0, 0, 0, 0.0, None);
            return Ok(());
        }
        let clamped_current = current.max(0).min(items.len() as i32 - 1);
        let bag = new_bag();
        let mut bag_guard = CallbackBagGuard::new(host, Arc::clone(&bag));
        let builder = new_builder(env, host)?;
        if !title.is_empty() {
            builder_set_title(env, &builder, &title)?;
        }
        if editable {
            let view = dialog_column(env, host)?;
            if !label.is_empty() {
                let lbl = make_label(env, host, &label, 14.0)?;
                let params = wrap_params(env)?;
                api::add_view(env, &view, &lbl, Some(&params))?;
            }
            let field = make_edit(env, host, &items[clamped_current as usize], 0x1)?;
            set_field_description(env, &field, &label, &title);
            let params = wrap_params(env)?;
            api::add_view(env, &view, &field, Some(&params))?;
            builder_set_view(env, &builder, &view)?;
            let field_global = global_ref(env, &field)?;
            let items_clone = items.clone();
            let submit = Arc::new(move |env: &mut JNIEnv, host: &HostRuntime, once: &Arc<AtomicBool>| {
                let chosen = api::get_text(env, &field_global);
                let mut index = clamped_current;
                for (i, item) in items_clone.iter().enumerate() {
                    if item == &chosen {
                        index = i as i32;
                        break;
                    }
                }
                finish_once(host, request_id, once, 1, index, 0, 0.0, None);
            });
            add_ok_cancel(env, host, &builder, request_id, &once, &bag, Some(submit))?;
            let dialog = builder_create(env, &builder)?;
            let dialog_global = global_ref(env, &dialog)?;
            show_alert(env, host, &dialog_global, request_id, &once, &bag)?;
            bag_guard.disarm();
            if !once.load(Ordering::SeqCst) {
                attach_done_submit(env, host, &field, &dialog_global, &bag);
                focus_input(env, host, &field, true, &bag);
            }
            return Ok(());
        }
        let view = dialog_column(env, host)?;
        if !label.is_empty() {
            let lbl = make_label(env, host, &label, 14.0)?;
            let params = new_object(
                env,
                "android/widget/LinearLayout$LayoutParams",
                "(II)V",
                &[JValue::Int(-1), JValue::Int(-2)],
            )?;
            set_field(
                env,
                &params,
                "android/view/ViewGroup$MarginLayoutParams",
                "bottomMargin",
                "I",
                JValue::Int(dp(host, 4.0)),
            )?;
            api::add_view(env, &view, &lbl, Some(&params))?;
        }
        let list = api::new_view(env, "android/widget/LinearLayout", host)?;
        api::call_void(env, &list, "android/widget/LinearLayout", "setOrientation", "(I)V", &[JValue::Int(1)])?;
        let dialog_slot: Arc<Mutex<Option<GlobalRef>>> = Arc::new(Mutex::new(None));
        let row_cb = register_cb(host, &bag, {
            let once = Arc::clone(&once);
            let dialog_slot = Arc::clone(&dialog_slot);
            let bag = Arc::clone(&bag);
            move |env, host, int_arg, _l, _d, _t| {
                finish_once(host, request_id, &once, 1, int_arg, 0, 0.0, None);
                if let Ok(guard) = dialog_slot.lock() {
                    if let Some(dialog) = guard.as_ref() {
                        let _ = api::call_void(env, dialog, "android/app/Dialog", "dismiss", "()V", &[]);
                    }
                }
                let _ = &bag;
            }
        });
        let ripple_id = selectable_item_resource_id(env, host);
        for (index, item) in items.iter().enumerate() {
            local_frame(env, |env| -> Result<(), String> {
            let row_text = if index as i32 == clamped_current {
                format!("\u{2713} {}", item)
            } else {
                item.clone()
            };
            let row = api::new_view(env, "android/widget/TextView", host)?;
            api::set_text(env, &row, &row_text)?;
            api::set_text_color(env, &row, host.android_theme.foreground)?;
            api::call_void(
                env,
                &row,
                "android/widget/TextView",
                "setTextSize",
                "(IF)V",
                &[
                    JValue::Int(0),
                    JValue::Float(host.android_theme.resolved_text_size_px(15.0)),
                ],
            )?;
            let center_v = api::gravity(env, "CENTER_VERTICAL");
            api::set_gravity(env, &row, "android/widget/TextView", center_v)?;
            api::set_minimum_size(env, &row, 0, dp(host, 48.0))?;
            let pad_h = dp(host, 8.0);
            let pad_v = dp(host, 12.0);
            api::set_padding(env, &row, pad_h, pad_v, pad_h, pad_v)?;
            api::call_void(env, &row, "android/view/View", "setClickable", "(Z)V", &[JValue::Bool(1)])?;
            api::call_void(env, &row, "android/view/View", "setFocusable", "(Z)V", &[JValue::Bool(1)])?;
            api::set_content_description(env, &row, &row_text)?;
            if let Some(resource_id) = ripple_id {
                let _ = api::call_void(
                    env,
                    &row,
                    "android/view/View",
                    "setBackgroundResource",
                    "(I)V",
                    &[JValue::Int(resource_id)],
                );
            }
            if let Ok(listener) = api::listener_ui_click(env, host, row_cb, index as i32) {
                let _ = api::call_void(
                    env,
                    &row,
                    "android/view/View",
                    "setOnClickListener",
                    "(Landroid/view/View$OnClickListener;)V",
                    &[JValue::Object(&listener)],
                );
            }
            let params = wrap_params(env)?;
            api::add_view(env, &list, &row, Some(&params))?;
                Ok(())
            })?;
        }
        let params = wrap_params(env)?;
        api::add_view(env, &view, &list, Some(&params))?;
        builder_set_view(env, &builder, &view)?;
        let cancel_cb = register_cb(host, &bag, {
            let once = Arc::clone(&once);
            move |_env, host, _i, _l, _d, _t| {
                finish_once(host, request_id, &once, 0, 0, 0, 0.0, None);
            }
        });
        builder_set_button(env, &builder, false, "Cancel", cancel_cb, host)?;
        let dialog = builder_create(env, &builder)?;
        let dialog_global = global_ref(env, &dialog)?;
        if let Ok(mut slot) = dialog_slot.lock() {
            *slot = Some(dialog_global.clone());
        }
        let result = show_alert(env, host, &dialog_global, request_id, &once, &bag);
        if result.is_ok() {
            bag_guard.disarm();
        }
        result
    })
}

// ---- Context menu ----------------------------------------------------------

pub(super) fn show_context_menu(
    host: &HostRuntime,
    request_id: u64,
    labels: &[String],
    enabled: &[bool],
    original_indices: &[i32],
) -> Result<(), String> {
    let labels = labels.to_vec();
    let enabled = enabled.to_vec();
    let original_indices = original_indices.to_vec();
    host.call_ui(move |env, host| {
        let once = Arc::new(AtomicBool::new(false));
        if !can_show(env, host) || labels.is_empty() {
            finish_once(host, request_id, &once, 0, 0, 0, 0.0, None);
            return Ok(());
        }
        let bag = new_bag();
        let mut bag_guard = CallbackBagGuard::new(host, Arc::clone(&bag));
        let view = dialog_column(env, host)?;
        let list = api::new_view(env, "android/widget/LinearLayout", host)?;
        api::call_void(env, &list, "android/widget/LinearLayout", "setOrientation", "(I)V", &[JValue::Int(1)])?;
        let dialog_slot: Arc<Mutex<Option<GlobalRef>>> = Arc::new(Mutex::new(None));
        let row_cb = register_cb(host, &bag, {
            let once = Arc::clone(&once);
            let dialog_slot = Arc::clone(&dialog_slot);
            move |env, host, int_arg, _l, _d, _t| {
                let original = original_indices
                    .get(int_arg.max(0) as usize)
                    .copied()
                    .unwrap_or(int_arg);
                finish_once(host, request_id, &once, 1, original, 0, 0.0, None);
                if let Ok(guard) = dialog_slot.lock() {
                    if let Some(dialog) = guard.as_ref() {
                        let _ = api::call_void(env, dialog, "android/app/Dialog", "dismiss", "()V", &[]);
                    }
                }
            }
        });
        let ripple_id = selectable_item_resource_id(env, host);
        for (index, text) in labels.iter().enumerate() {
            local_frame(env, |env| -> Result<(), String> {
            let is_enabled = enabled.get(index).copied().unwrap_or(false);
            let row = api::new_view(env, "android/widget/TextView", host)?;
            api::set_text(env, &row, text)?;
            api::call_void(
                env,
                &row,
                "android/widget/TextView",
                "setTextSize",
                "(IF)V",
                &[
                    JValue::Int(0),
                    JValue::Float(host.android_theme.resolved_text_size_px(15.0)),
                ],
            )?;
            api::set_text_color(
                env,
                &row,
                if is_enabled {
                    host.android_theme.foreground
                } else {
                    host.android_theme.muted_foreground
                },
            )?;
            api::call_void(
                env,
                &row,
                "android/view/View",
                "setAlpha",
                "(F)V",
                &[JValue::Float(if is_enabled { 1.0 } else { 0.55 })],
            )?;
            let pad_h = dp(host, 20.0);
            let pad_v = dp(host, 14.0);
            api::set_padding(env, &row, pad_h, pad_v, pad_h, pad_v)?;
            api::call_void(env, &row, "android/view/View", "setEnabled", "(Z)V", &[JValue::Bool(bool_arg(is_enabled))])?;
            if is_enabled {
                if let Ok(listener) = api::listener_ui_click(env, host, row_cb, index as i32) {
                    let _ = api::call_void(
                        env,
                        &row,
                        "android/view/View",
                        "setOnClickListener",
                        "(Landroid/view/View$OnClickListener;)V",
                        &[JValue::Object(&listener)],
                    );
                }
            }
            if let Some(resource_id) = ripple_id {
                let _ = api::call_void(
                    env,
                    &row,
                    "android/view/View",
                    "setBackgroundResource",
                    "(I)V",
                    &[JValue::Int(resource_id)],
                );
            }
            api::call_void(
                env,
                &row,
                "android/view/View",
                "setFocusable",
                "(Z)V",
                &[JValue::Bool(bool_arg(is_enabled))],
            )?;
            let params = wrap_params(env)?;
            api::add_view(env, &list, &row, Some(&params))?;
                Ok(())
            })?;
        }
        let scroll = api::new_view(env, "android/widget/ScrollView", host)?;
        let list_params = new_object(
            env,
            "android/widget/FrameLayout$LayoutParams",
            "(II)V",
            &[JValue::Int(-1), JValue::Int(-2)],
        )?;
        api::add_view(env, &scroll, &list, Some(&list_params))?;
        let params = wrap_params(env)?;
        api::add_view(env, &view, &scroll, Some(&params))?;
        let builder = new_builder(env, host)?;
        builder_set_view(env, &builder, &view)?;
        let cancel_cb = register_cb(host, &bag, {
            let once = Arc::clone(&once);
            move |_env, host, _i, _l, _d, _t| {
                finish_once(host, request_id, &once, 0, 0, 0, 0.0, None);
            }
        });
        builder_set_button(env, &builder, false, "Cancel", cancel_cb, host)?;
        let dialog = builder_create(env, &builder)?;
        let dialog_global = global_ref(env, &dialog)?;
        if let Ok(mut slot) = dialog_slot.lock() {
            *slot = Some(dialog_global.clone());
        }
        let result = show_alert(env, host, &dialog_global, request_id, &once, &bag);
        if result.is_ok() {
            bag_guard.disarm();
        }
        result
    })
}

// ---- Colour picker ---------------------------------------------------------

struct ColorViews {
    preset: GlobalRef,
    seek_r: GlobalRef,
    seek_g: GlobalRef,
    seek_b: GlobalRef,
    value_r: GlobalRef,
    value_g: GlobalRef,
    value_b: GlobalRef,
    hex: GlobalRef,
    preview: GlobalRef,
}

fn named_color_rgb(kind: i32) -> i32 {
    match kind {
        1 => 0x000000,
        2 => 0xFFFFFF,
        3 => 0xFF0000,
        4 => 0x008000,
        5 => 0x0000FF,
        _ => 0x000000,
    }
}

fn refresh_color(env: &mut JNIEnv, host: &HostRuntime, views: &ColorViews) {
    let r = api::call_i32(env, &views.seek_r, "android/widget/ProgressBar", "getProgress", "()I", &[]).unwrap_or(0);
    let g = api::call_i32(env, &views.seek_g, "android/widget/ProgressBar", "getProgress", "()I", &[]).unwrap_or(0);
    let b = api::call_i32(env, &views.seek_b, "android/widget/ProgressBar", "getProgress", "()I", &[]).unwrap_or(0);
    let _ = api::set_text(env, &views.value_r, &r.to_string());
    let _ = api::set_text(env, &views.value_g, &g.to_string());
    let _ = api::set_text(env, &views.value_b, &b.to_string());
    let hex_value = format!("#{:02X}{:02X}{:02X}", r, g, b);
    let _ = api::set_text(env, &views.hex, &hex_value);
    let _ = api::set_content_description(env, &views.hex, &format!("Hex color {hex_value}"));
    if let Ok(preview) = new_object(env, "android/graphics/drawable/GradientDrawable", "()V", &[]) {
        let _ = api::call_void(env, &preview, "android/graphics/drawable/GradientDrawable", "setShape", "(I)V", &[JValue::Int(0)]);
        let _ = api::call_void(
            env,
            &preview,
            "android/graphics/drawable/GradientDrawable",
            "setColor",
            "(I)V",
            &[JValue::Int(api::color_from_rgb(r, g, b))],
        );
        let _ = api::call_void(
            env,
            &preview,
            "android/graphics/drawable/GradientDrawable",
            "setStroke",
            "(II)V",
            &[JValue::Int(dp(host, 1.0).max(1)), JValue::Int(host.android_theme.border)],
        );
        let _ = api::set_background_drawable(env, &views.preview, Some(&preview));
    }
    let _ = api::set_content_description(
        env,
        &views.preview,
        &format!("Color preview {hex_value} RGB {r}, {g}, {b}"),
    );
}

fn make_spinner<'local>(
    env: &mut JNIEnv<'local>,
    host: &HostRuntime,
    items: &[String],
) -> Result<JObject<'local>, String> {
    let spinner = api::new_view(env, "android/widget/Spinner", host)?;
    let layout_id = get_static_field(env, "android/R$layout", "simple_spinner_item", "I")
        .and_then(ret_int)?;
    let dropdown_id = get_static_field(env, "android/R$layout", "simple_spinner_dropdown_item", "I")
        .and_then(ret_int)?;
    let array = string_array(env, items)?;
    let adapter = api::call_obj(
        env,
        host.ui.as_obj(),
        "dev/rsfusion/android/host/AndroidHost",
        "newColorArrayAdapter",
        "(I[Ljava/lang/String;I)Ldev/rsfusion/android/host/AndroidHost$ColorArrayAdapter;",
        &[
            JValue::Int(layout_id),
            JValue::Object(&array),
            JValue::Int(host.android_theme.foreground),
        ],
    )?;
    api::call_void(env, &adapter, "android/widget/ArrayAdapter", "setDropDownViewResource", "(I)V", &[JValue::Int(dropdown_id)])?;
    api::call_void(
        env,
        &spinner,
        "android/widget/Spinner",
        "setAdapter",
        "(Landroid/widget/SpinnerAdapter;)V",
        &[JValue::Object(&adapter)],
    )?;
    Ok(spinner)
}

pub(super) fn show_color(
    host: &HostRuntime,
    request_id: u64,
    initial_kind: i32,
    initial_rgb: i32,
) -> Result<(), String> {
    host.call_ui(move |env, host| {
        let once = Arc::new(AtomicBool::new(false));
        if !can_show(env, host) {
            finish_once(host, request_id, &once, 0, 0, 0, 0.0, None);
            return Ok(());
        }
        let kind = initial_kind.clamp(0, 6);
        let rgb = if kind == 0 {
            host.android_theme.foreground & 0x00FF_FFFF
        } else if kind == 6 {
            initial_rgb & 0x00FF_FFFF
        } else {
            named_color_rgb(kind)
        };
        let view = dialog_column(env, host)?;
        let label_params = wrap_params(env)?;
        let preset_label = make_label(env, host, "Preset", 14.0)?;
        api::add_view(env, &view, &preset_label, Some(&label_params))?;
        let presets = vec![
            "Default (Inherit)".to_string(),
            "Black".to_string(),
            "White".to_string(),
            "Red".to_string(),
            "Green".to_string(),
            "Blue".to_string(),
            "Custom".to_string(),
        ];
        let spinner = make_spinner(env, host, &presets)?;
        api::call_void(env, &spinner, "android/widget/AdapterView", "setSelection", "(I)V", &[JValue::Int(kind)])?;
        api::set_content_description(env, &spinner, "Color preset")?;
        let params = wrap_params(env)?;
        api::add_view(env, &view, &spinner, Some(&params))?;

        let preview_wrap = api::new_view(env, "android/widget/LinearLayout", host)?;
        api::call_void(env, &preview_wrap, "android/widget/LinearLayout", "setOrientation", "(I)V", &[JValue::Int(0)])?;
        let center_v = api::gravity(env, "CENTER_VERTICAL");
        api::call_void(env, &preview_wrap, "android/widget/LinearLayout", "setGravity", "(I)V", &[JValue::Int(center_v)])?;
        let preview = api::new_view(env, "android/view/View", host)?;
        api::set_content_description(env, &preview, "Color preview")?;
        let preview_child_params = new_object(
            env,
            "android/widget/LinearLayout$LayoutParams",
            "(II)V",
            &[JValue::Int(-1), JValue::Int(dp(host, 32.0))],
        )?;
        api::add_view(env, &preview_wrap, &preview, Some(&preview_child_params))?;
        let preview_params = new_object(
            env,
            "android/widget/LinearLayout$LayoutParams",
            "(II)V",
            &[JValue::Int(-1), JValue::Int(dp(host, 32.0))],
        )?;
        set_field(env, &preview_params, "android/view/ViewGroup$MarginLayoutParams", "topMargin", "I", JValue::Int(dp(host, 8.0)))?;
        set_field(env, &preview_params, "android/view/ViewGroup$MarginLayoutParams", "bottomMargin", "I", JValue::Int(dp(host, 8.0)))?;
        api::add_view(env, &view, &preview_wrap, Some(&preview_params))?;

        let make_slider_row = |env: &mut JNIEnv,
                               host: &HostRuntime,
                               view: &JObject<'_>,
                               name: &str|
         -> Result<(GlobalRef, GlobalRef), String> {
            let row = api::new_view(env, "android/widget/LinearLayout", host)?;
            api::call_void(env, &row, "android/widget/LinearLayout", "setOrientation", "(I)V", &[JValue::Int(0)])?;
            let center_v = api::gravity(env, "CENTER_VERTICAL");
            api::call_void(env, &row, "android/widget/LinearLayout", "setGravity", "(I)V", &[JValue::Int(center_v)])?;
            let name_label = make_label(env, host, name, 14.0)?;
            let name_params = new_object(
                env,
                "android/widget/LinearLayout$LayoutParams",
                "(II)V",
                &[JValue::Int(dp(host, 20.0)), JValue::Int(-2)],
            )?;
            api::add_view(env, &row, &name_label, Some(&name_params))?;
            let bar = api::new_view(env, "android/widget/SeekBar", host)?;
            api::call_void(env, &bar, "android/widget/ProgressBar", "setMax", "(I)V", &[JValue::Int(255)])?;
            api::set_content_description(env, &bar, &format!("{name} channel"))?;
            let bar_params = new_object(
                env,
                "android/widget/LinearLayout$LayoutParams",
                "(IIF)V",
                &[JValue::Int(0), JValue::Int(-2), JValue::Float(1.0)],
            )?;
            api::add_view(env, &row, &bar, Some(&bar_params))?;
            let value = make_label(env, host, "0", 14.0)?;
            let value_params = new_object(
                env,
                "android/widget/LinearLayout$LayoutParams",
                "(II)V",
                &[JValue::Int(dp(host, 42.0)), JValue::Int(-2)],
            )?;
            api::add_view(env, &row, &value, Some(&value_params))?;
            let row_params = wrap_params(env)?;
            api::add_view(env, view, &row, Some(&row_params))?;
            Ok((global_ref(env, &bar)?, global_ref(env, &value)?))
        };
        let (seek_r, value_r) = make_slider_row(env, host, &view, "R")?;
        let (seek_g, value_g) = make_slider_row(env, host, &view, "G")?;
        let (seek_b, value_b) = make_slider_row(env, host, &view, "B")?;
        let hex = make_label(env, host, "#000000", 14.0)?;
        api::set_content_description(env, &hex, "Hex color value")?;
        let hex_params = wrap_params(env)?;
        api::add_view(env, &view, &hex, Some(&hex_params))?;
        let views = ColorViews {
            preset: global_ref(env, &spinner)?,
            seek_r: seek_r.clone(),
            seek_g: seek_g.clone(),
            seek_b: seek_b.clone(),
            value_r,
            value_g,
            value_b,
            hex: global_ref(env, &hex)?,
            preview: global_ref(env, &preview)?,
        };
        // Initial values with updating guard.
        let updating = Arc::new(AtomicBool::new(true));
        let _ = api::call_void(env, &views.seek_r, "android/widget/ProgressBar", "setProgress", "(I)V", &[JValue::Int((rgb >> 16) & 0xFF)]);
        let _ = api::call_void(env, &views.seek_g, "android/widget/ProgressBar", "setProgress", "(I)V", &[JValue::Int((rgb >> 8) & 0xFF)]);
        let _ = api::call_void(env, &views.seek_b, "android/widget/ProgressBar", "setProgress", "(I)V", &[JValue::Int(rgb & 0xFF)]);
        refresh_color(env, host, &views);
        updating.store(false, Ordering::SeqCst);

        let bag = new_bag();
        let mut bag_guard = CallbackBagGuard::new(host, Arc::clone(&bag));
        let view_refs = Arc::new(ColorViewRefs {
            preset: views.preset.clone(),
            seek_r: views.seek_r.clone(),
            seek_g: views.seek_g.clone(),
            seek_b: views.seek_b.clone(),
            value_r: views.value_r.clone(),
            value_g: views.value_g.clone(),
            value_b: views.value_b.clone(),
            hex: views.hex.clone(),
            preview: views.preview.clone(),
        });
        {
            let refs = Arc::clone(&view_refs);
            let updating = Arc::clone(&updating);
            let callback = register_cb(host, &bag, move |env, host, _i, _l, _d, _t| {
                if updating.load(Ordering::SeqCst) {
                    return;
                }
                if let Ok(position) = api::call_i32(
                    env,
                    &refs.preset,
                    "android/widget/AdapterView",
                    "getSelectedItemPosition",
                    "()I",
                    &[],
                ) {
                    if position != 6 {
                        updating.store(true, Ordering::SeqCst);
                        let _ = api::call_void(
                            env,
                            &refs.preset,
                            "android/widget/AdapterView",
                            "setSelection",
                            "(I)V",
                            &[JValue::Int(6)],
                        );
                        updating.store(false, Ordering::SeqCst);
                    }
                }
                let views = ColorViews {
                    preset: refs.preset.clone(),
                    seek_r: refs.seek_r.clone(),
                    seek_g: refs.seek_g.clone(),
                    seek_b: refs.seek_b.clone(),
                    value_r: refs.value_r.clone(),
                    value_g: refs.value_g.clone(),
                    value_b: refs.value_b.clone(),
                    hex: refs.hex.clone(),
                    preview: refs.preview.clone(),
                };
                refresh_color(env, host, &views);
            });
            let listener = api::listener_ui_seek(env, host, callback)?;
            for seek in [&seek_r, &seek_g, &seek_b] {
                let _ = api::call_void(
                    env,
                    seek,
                    "android/widget/SeekBar",
                    "setOnSeekBarChangeListener",
                    "(Landroid/widget/SeekBar$OnSeekBarChangeListener;)V",
                    &[JValue::Object(&listener)],
                );
            }
        }
        // Spinner preset selection listener.
        let preset_cb = register_cb(host, &bag, {
            let refs = Arc::clone(&view_refs);
            let updating = Arc::clone(&updating);
            move |env, host, position, _l, _d, _t| {
                if updating.load(Ordering::SeqCst) {
                    return;
                }
                updating.store(true, Ordering::SeqCst);
                if position != 6 {
                    let chosen = if position == 0 {
                        host.android_theme.foreground & 0x00FF_FFFF
                    } else {
                        named_color_rgb(position)
                    };
                    let _ = api::call_void(env, &refs.seek_r, "android/widget/ProgressBar", "setProgress", "(I)V", &[JValue::Int((chosen >> 16) & 0xFF)]);
                    let _ = api::call_void(env, &refs.seek_g, "android/widget/ProgressBar", "setProgress", "(I)V", &[JValue::Int((chosen >> 8) & 0xFF)]);
                    let _ = api::call_void(env, &refs.seek_b, "android/widget/ProgressBar", "setProgress", "(I)V", &[JValue::Int(chosen & 0xFF)]);
                }
                let views = ColorViews {
                    preset: refs.preset.clone(),
                    seek_r: refs.seek_r.clone(),
                    seek_g: refs.seek_g.clone(),
                    seek_b: refs.seek_b.clone(),
                    value_r: refs.value_r.clone(),
                    value_g: refs.value_g.clone(),
                    value_b: refs.value_b.clone(),
                    hex: refs.hex.clone(),
                    preview: refs.preview.clone(),
                };
                refresh_color(env, host, &views);
                updating.store(false, Ordering::SeqCst);
            }
        });
        let preset_listener = api::listener_ui_item_selected(env, host, preset_cb)?;
        api::call_void(
            env,
            &views.preset,
            "android/widget/AdapterView",
            "setOnItemSelectedListener",
            "(Landroid/widget/AdapterView$OnItemSelectedListener;)V",
            &[JValue::Object(&preset_listener)],
        )?;

        let builder = new_builder(env, host)?;
        builder_set_title(env, &builder, "Select Colour")?;
        builder_set_view(env, &builder, &view)?;
        let refs = Arc::clone(&view_refs);
        let submit = Arc::new(move |env: &mut JNIEnv, host: &HostRuntime, once: &Arc<AtomicBool>| {
            let mut position = api::call_i32(env, &refs.preset, "android/widget/AdapterView", "getSelectedItemPosition", "()I", &[]).unwrap_or(0);
            if !(0..=6).contains(&position) {
                position = 0;
            }
            let r = api::call_i32(env, &refs.seek_r, "android/widget/ProgressBar", "getProgress", "()I", &[]).unwrap_or(0) as i64;
            let g = api::call_i32(env, &refs.seek_g, "android/widget/ProgressBar", "getProgress", "()I", &[]).unwrap_or(0) as i64;
            let b = api::call_i32(env, &refs.seek_b, "android/widget/ProgressBar", "getProgress", "()I", &[]).unwrap_or(0) as i64;
            let rgb_packed = (r << 16) | (g << 8) | b;
            if position == 6 {
                finish_once(host, request_id, once, 1, 6, rgb_packed, 0.0, None);
            } else {
                let known = if position == 0 {
                    0
                } else {
                    named_color_rgb(position) as i64 & 0xFFFFFF
                };
                finish_once(host, request_id, once, 1, position, known, 0.0, None);
            }
        });
        add_ok_cancel(env, host, &builder, request_id, &once, &bag, Some(submit))?;
        let dialog = builder_create(env, &builder)?;
        let dialog_global = global_ref(env, &dialog)?;
        let result = show_alert(env, host, &dialog_global, request_id, &once, &bag);
        if result.is_ok() {
            bag_guard.disarm();
        }
        result
    })
}

struct ColorViewRefs {
    preset: GlobalRef,
    seek_r: GlobalRef,
    seek_g: GlobalRef,
    seek_b: GlobalRef,
    value_r: GlobalRef,
    value_g: GlobalRef,
    value_b: GlobalRef,
    hex: GlobalRef,
    preview: GlobalRef,
}

// ---- Font picker -----------------------------------------------------------

struct FontViews {
    family_spinner: GlobalRef,
    size_field: GlobalRef,
    size_slider: GlobalRef,
    bold: GlobalRef,
    italic: GlobalRef,
    underline: GlobalRef,
    strikeout: GlobalRef,
    preview: GlobalRef,
}

fn refresh_font_preview(env: &mut JNIEnv, host: &HostRuntime, views: &FontViews, families: &[String], default_size: i32) {
    let family_idx = api::call_i32(env, &views.family_spinner, "android/widget/AdapterView", "getSelectedItemPosition", "()I", &[]).unwrap_or(0);
    let family = families.get(family_idx.max(0) as usize).cloned().unwrap_or_else(|| "sans-serif".to_string());
    let size_text = api::get_text(env, &views.size_field);
    let parsed_size = parse_long_strict(&size_text).and_then(|v| (1..=512).contains(&v).then_some(v as i32));
    let effective_size = parsed_size.unwrap_or(default_size.clamp(1, 512));
    let bold = call_bool(env, &views.bold, "android/widget/CompoundButton", "isChecked", "()Z");
    let italic = call_bool(env, &views.italic, "android/widget/CompoundButton", "isChecked", "()Z");
    let underline = call_bool(env, &views.underline, "android/widget/CompoundButton", "isChecked", "()Z");
    let strikeout = call_bool(env, &views.strikeout, "android/widget/CompoundButton", "isChecked", "()Z");
    if let Ok(tf) = theme::typeface_for(env, &family, bold, italic) {
        let _ = api::call_void(
            env,
            &views.preview,
            "android/widget/TextView",
            "setTypeface",
            "(Landroid/graphics/Typeface;)V",
            &[JValue::Object(&tf)],
        );
    }
    let preview_sp = (effective_size as f32 * 0.75).clamp(8.0, 40.0);
    let _ = api::call_void(
        env,
        &views.preview,
        "android/widget/TextView",
        "setTextSize",
        "(IF)V",
        &[JValue::Int(2), JValue::Float(preview_sp)],
    );
    let mut flags = api::call_i32(env, &views.preview, "android/widget/TextView", "getPaintFlags", "()I", &[]).unwrap_or(0);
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
    let _ = api::call_void(
        env,
        &views.preview,
        "android/widget/TextView",
        "setPaintFlags",
        "(I)V",
        &[JValue::Int(flags)],
    );
    let mut description = format!("Font preview {family}, {effective_size} point");
    if bold {
        description.push_str(", bold");
    }
    if italic {
        description.push_str(", italic");
    }
    if underline {
        description.push_str(", underline");
    }
    if strikeout {
        description.push_str(", strikeout");
    }
    let _ = api::set_content_description(env, &views.preview, &description);
    let _ = host;
}

pub(super) fn make_checkbox<'local>(
    env: &mut JNIEnv<'local>,
    host: &HostRuntime,
    text: &str,
    checked: bool,
) -> Result<JObject<'local>, String> {
    let checkbox = api::new_view(env, "android/widget/CheckBox", host)?;
    api::set_text(env, &checkbox, text)?;
    api::set_text_color(env, &checkbox, host.android_theme.foreground)?;
    api::call_void(
        env,
        &checkbox,
        "android/widget/CompoundButton",
        "setChecked",
        "(Z)V",
        &[JValue::Bool(bool_arg(checked))],
    )?;
    Ok(checkbox)
}

pub(super) fn show_font(
    host: &HostRuntime,
    request_id: u64,
    family: &str,
    point_size: i32,
    bold: bool,
    italic: bool,
    underline: bool,
    strikeout: bool,
) -> Result<(), String> {
    let family = family.to_string();
    host.call_ui(move |env, host| {
        let once = Arc::new(AtomicBool::new(false));
        if !can_show(env, host) {
            finish_once(host, request_id, &once, 0, 0, 0, 0.0, None);
            return Ok(());
        }
        let mut family_labels = vec!["Sans Serif".to_string(), "Serif".to_string(), "Monospace".to_string()];
        let mut family_values = vec!["sans-serif".to_string(), "serif".to_string(), "monospace".to_string()];
        let mut selected_family = 0i32;
        let initial_family = family.trim().to_string();
        if initial_family.eq_ignore_ascii_case("serif") {
            selected_family = 1;
        } else if initial_family.eq_ignore_ascii_case("monospace")
            || initial_family.eq_ignore_ascii_case("mono")
        {
            selected_family = 2;
        } else if !initial_family.is_empty()
            && !initial_family.eq_ignore_ascii_case("sans-serif")
            && !initial_family.eq_ignore_ascii_case("sans serif")
            && !initial_family.eq_ignore_ascii_case("system")
            && !initial_family.eq_ignore_ascii_case("system-ui")
        {
            family_labels.push(initial_family.clone());
            family_values.push(initial_family.clone());
            selected_family = 3;
        }
        let view = dialog_column(env, host)?;
        let family_label = make_label(env, host, "Family", 14.0)?;
        let params = wrap_params(env)?;
        api::add_view(env, &view, &family_label, Some(&params))?;
        let family_spinner = make_spinner(env, host, &family_labels)?;
        api::call_void(env, &family_spinner, "android/widget/AdapterView", "setSelection", "(I)V", &[JValue::Int(selected_family)])?;
        api::set_content_description(env, &family_spinner, "Font family")?;
        let params = wrap_params(env)?;
        api::add_view(env, &view, &family_spinner, Some(&params))?;

        let size_row = api::new_view(env, "android/widget/LinearLayout", host)?;
        api::call_void(env, &size_row, "android/widget/LinearLayout", "setOrientation", "(I)V", &[JValue::Int(0)])?;
        let center_v = api::gravity(env, "CENTER_VERTICAL");
        api::call_void(env, &size_row, "android/widget/LinearLayout", "setGravity", "(I)V", &[JValue::Int(center_v)])?;
        let size_label = make_label(env, host, "Size", 14.0)?;
        let size_label_params = new_object(env, "android/widget/LinearLayout$LayoutParams", "(II)V", &[JValue::Int(dp(host, 44.0)), JValue::Int(-2)])?;
        api::add_view(env, &size_row, &size_label, Some(&size_label_params))?;
        let size_field = make_edit(env, host, &point_size.to_string(), 0x2)?;
        api::set_content_description(env, &size_field, "Font size")?;
        let size_field_params = new_object(env, "android/widget/LinearLayout$LayoutParams", "(II)V", &[JValue::Int(dp(host, 72.0)), JValue::Int(-2)])?;
        api::add_view(env, &size_row, &size_field, Some(&size_field_params))?;
        let size_slider = api::new_view(env, "android/widget/SeekBar", host)?;
        api::set_content_description(env, &size_slider, "Font size slider")?;
        api::call_void(env, &size_slider, "android/widget/ProgressBar", "setMax", "(I)V", &[JValue::Int(511)])?;
        api::call_void(
            env,
            &size_slider,
            "android/widget/ProgressBar",
            "setProgress",
            "(I)V",
            &[JValue::Int((point_size - 1).clamp(0, 511))],
        )?;
        let slider_params = new_object(env, "android/widget/LinearLayout$LayoutParams", "(IIF)V", &[JValue::Int(0), JValue::Int(-2), JValue::Float(1.0)])?;
        api::add_view(env, &size_row, &size_slider, Some(&slider_params))?;
        let size_params = wrap_params(env)?;
        set_field(env, &size_params, "android/view/ViewGroup$MarginLayoutParams", "topMargin", "I", JValue::Int(dp(host, 8.0)))?;
        api::add_view(env, &view, &size_row, Some(&size_params))?;

        let bold_box = make_checkbox(env, host, "Bold", bold)?;
        let italic_box = make_checkbox(env, host, "Italic", italic)?;
        let style_row1 = api::new_view(env, "android/widget/LinearLayout", host)?;
        api::call_void(env, &style_row1, "android/widget/LinearLayout", "setOrientation", "(I)V", &[JValue::Int(0)])?;
        let p1 = new_object(env, "android/widget/LinearLayout$LayoutParams", "(IIF)V", &[JValue::Int(0), JValue::Int(-2), JValue::Float(1.0)])?;
        let p2 = new_object(env, "android/widget/LinearLayout$LayoutParams", "(IIF)V", &[JValue::Int(0), JValue::Int(-2), JValue::Float(1.0)])?;
        api::add_view(env, &style_row1, &bold_box, Some(&p1))?;
        api::add_view(env, &style_row1, &italic_box, Some(&p2))?;
        let params = wrap_params(env)?;
        api::add_view(env, &view, &style_row1, Some(&params))?;

        let underline_box = make_checkbox(env, host, "Underline", underline)?;
        let strikeout_box = make_checkbox(env, host, "Strikeout", strikeout)?;
        let style_row2 = api::new_view(env, "android/widget/LinearLayout", host)?;
        api::call_void(env, &style_row2, "android/widget/LinearLayout", "setOrientation", "(I)V", &[JValue::Int(0)])?;
        let p3 = new_object(env, "android/widget/LinearLayout$LayoutParams", "(IIF)V", &[JValue::Int(0), JValue::Int(-2), JValue::Float(1.0)])?;
        let p4 = new_object(env, "android/widget/LinearLayout$LayoutParams", "(IIF)V", &[JValue::Int(0), JValue::Int(-2), JValue::Float(1.0)])?;
        api::add_view(env, &style_row2, &underline_box, Some(&p3))?;
        api::add_view(env, &style_row2, &strikeout_box, Some(&p4))?;
        let params = wrap_params(env)?;
        api::add_view(env, &view, &style_row2, Some(&params))?;

        let preview = make_label(env, host, "Sample Text", 14.0)?;
        api::set_content_description(env, &preview, "Font preview")?;
        let center = api::gravity(env, "CENTER");
        api::set_gravity(env, &preview, "android/widget/TextView", center)?;
        api::set_padding(env, &preview, dp(host, 8.0), dp(host, 12.0), dp(host, 8.0), dp(host, 12.0))?;
        let params = wrap_params(env)?;
        api::add_view(env, &view, &preview, Some(&params))?;

        let views = FontViews {
            family_spinner: global_ref(env, &family_spinner)?,
            size_field: global_ref(env, &size_field)?,
            size_slider: global_ref(env, &size_slider)?,
            bold: global_ref(env, &bold_box)?,
            italic: global_ref(env, &italic_box)?,
            underline: global_ref(env, &underline_box)?,
            strikeout: global_ref(env, &strikeout_box)?,
            preview: global_ref(env, &preview)?,
        };
        refresh_font_preview(env, host, &views, &family_values, point_size);

        let bag = new_bag();
        let mut bag_guard = CallbackBagGuard::new(host, Arc::clone(&bag));
        let updating = Arc::new(AtomicBool::new(false));
        let families = Arc::new(family_values.clone());
        let make_views = |views: &FontViews| FontViews {
            family_spinner: views.family_spinner.clone(),
            size_field: views.size_field.clone(),
            size_slider: views.size_slider.clone(),
            bold: views.bold.clone(),
            italic: views.italic.clone(),
            underline: views.underline.clone(),
            strikeout: views.strikeout.clone(),
            preview: views.preview.clone(),
        };
        let fviews = Arc::new(make_views(&views));
        // Size slider listener.
        let slider_cb = register_cb(host, &bag, {
            let fviews = Arc::clone(&fviews);
            let updating = Arc::clone(&updating);
            let families = Arc::clone(&families);
            move |env, host, progress, _l, _d, _t| {
                if updating.load(Ordering::SeqCst) {
                    return;
                }
                updating.store(true, Ordering::SeqCst);
                let _ = api::set_text(env, &fviews.size_field, &(progress + 1).to_string());
                updating.store(false, Ordering::SeqCst);
                refresh_font_preview(env, host, &fviews, &families, point_size);
            }
        });
        let slider_listener = api::listener_ui_seek(env, host, slider_cb)?;
        api::call_void(
            env,
            &views.size_slider,
            "android/widget/SeekBar",
            "setOnSeekBarChangeListener",
            "(Landroid/widget/SeekBar$OnSeekBarChangeListener;)V",
            &[JValue::Object(&slider_listener)],
        )?;
        // Size field watcher.
        let field_cb = register_cb(host, &bag, {
            let fviews = Arc::clone(&fviews);
            let updating = Arc::clone(&updating);
            let families = Arc::clone(&families);
            move |env, host, _i, _l, _d, text| {
                if updating.load(Ordering::SeqCst) {
                    return;
                }
                let value = text.unwrap_or_default();
                if let Some(parsed) = parse_long_strict(&value) {
                    if (1..=512).contains(&parsed) {
                        updating.store(true, Ordering::SeqCst);
                        let _ = api::call_void(
                            env,
                            &fviews.size_slider,
                            "android/widget/ProgressBar",
                            "setProgress",
                            "(I)V",
                            &[JValue::Int(parsed as i32 - 1)],
                        );
                        updating.store(false, Ordering::SeqCst);
                    }
                }
                refresh_font_preview(env, host, &fviews, &families, point_size);
            }
        });
        let watcher = api::listener_ui_text_watcher(env, host, field_cb, 0)?;
        api::call_void(
            env,
            &views.size_field,
            "android/widget/TextView",
            "addTextChangedListener",
            "(Landroid/text/TextWatcher;)V",
            &[JValue::Object(&watcher)],
        )?;
        // Spinner listener.
        let spinner_cb = register_cb(host, &bag, {
            let fviews = Arc::clone(&fviews);
            let families = Arc::clone(&families);
            move |env, host, _i, _l, _d, _t| {
                refresh_font_preview(env, host, &fviews, &families, point_size);
            }
        });
        let spinner_listener = api::listener_ui_item_selected(env, host, spinner_cb)?;
        api::call_void(
            env,
            &views.family_spinner,
            "android/widget/AdapterView",
            "setOnItemSelectedListener",
            "(Landroid/widget/AdapterView$OnItemSelectedListener;)V",
            &[JValue::Object(&spinner_listener)],
        )?;
        // Checkbox listeners.
        {
            let fviews = Arc::clone(&fviews);
            let families = Arc::clone(&families);
            let cb = register_cb(host, &bag, move |env, host, _i, _l, _d, _t| {
                refresh_font_preview(env, host, &fviews, &families, point_size);
            });
            let listener = api::listener_ui_checked(env, host, cb)?;
            for check in [&bold_box, &italic_box, &underline_box, &strikeout_box] {
                let _ = api::call_void(
                    env,
                    check,
                    "android/widget/CompoundButton",
                    "setOnCheckedChangeListener",
                    "(Landroid/widget/CompoundButton$OnCheckedChangeListener;)V",
                    &[JValue::Object(&listener)],
                );
            }
        }

        let builder = new_builder(env, host)?;
        builder_set_title(env, &builder, "Select Font")?;
        builder_set_view(env, &builder, &view)?;
        let fviews_submit = Arc::clone(&fviews);
        let families_submit = Arc::clone(&families);
        let submit = Arc::new(move |env: &mut JNIEnv, host: &HostRuntime, once: &Arc<AtomicBool>| {
            let count = families_submit.len() as i32;
            let mut family_index = api::call_i32(env, &fviews_submit.family_spinner, "android/widget/AdapterView", "getSelectedItemPosition", "()I", &[]).unwrap_or(0);
            family_index = family_index.clamp(0, (count - 1).max(0));
            let chosen_family = families_submit
                .get(family_index as usize)
                .cloned()
                .unwrap_or_else(|| "sans-serif".to_string());
            let raw = api::get_text(env, &fviews_submit.size_field);
            let chosen_size = parse_long_strict(&raw)
                .filter(|v| (1..=512).contains(v))
                .map(|v| v as i32)
                .unwrap_or(point_size);
            let mut flags = 0i32;
            if call_bool(env, &fviews_submit.bold, "android/widget/CompoundButton", "isChecked", "()Z") {
                flags |= 1;
            }
            if call_bool(env, &fviews_submit.italic, "android/widget/CompoundButton", "isChecked", "()Z") {
                flags |= 2;
            }
            if call_bool(env, &fviews_submit.underline, "android/widget/CompoundButton", "isChecked", "()Z") {
                flags |= 4;
            }
            if call_bool(env, &fviews_submit.strikeout, "android/widget/CompoundButton", "isChecked", "()Z") {
                flags |= 8;
            }
            finish_once(host, request_id, once, 1, flags, chosen_size as i64, 0.0, Some(chosen_family));
        });
        add_ok_cancel(env, host, &builder, request_id, &once, &bag, Some(submit))?;
        let dialog = builder_create(env, &builder)?;
        let dialog_global = global_ref(env, &dialog)?;
        show_alert(env, host, &dialog_global, request_id, &once, &bag)?;
        bag_guard.disarm();
        if !once.load(Ordering::SeqCst) {
            attach_done_submit(env, host, &size_field, &dialog_global, &bag);
        }
        Ok(())
    })
}

// ---- Progress dialogs ------------------------------------------------------

fn progress_fraction(min: i64, max: i64, value: i64) -> f64 {
    if max > min {
        let span = max as f64 - min as f64;
        if !(span > 0.0) || !span.is_finite() {
            return if value >= max { 1.0 } else { 0.0 };
        }
        ((value as f64 - min as f64) / span).clamp(0.0, 1.0)
    } else if value >= max {
        1.0
    } else {
        0.0
    }
}

fn mark_progress_cancelled(env: &mut JNIEnv, host: &HostRuntime, id: u64) {
    let should_notify = {
        let mut progress = host
            .ui_state
            .progress_dialogs
            .lock()
            .unwrap_or_else(|e| e.into_inner());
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

pub(super) fn open_progress(
    host: &HostRuntime,
    id: u64,
    title: &str,
    label: &str,
    min: i64,
    max: i64,
    cancelable: bool,
) -> Result<bool, String> {
    let title = title.to_string();
    let label = label.to_string();
    host.call_ui(move |env, host| {
        if id == 0 || !can_show(env, host) {
            return Ok(false);
        }
        // Close any existing duplicate id first.
        if host
            .ui_state
            .progress_dialogs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(&id)
        {
            if let Some(pending) = host
                .ui_state
                .progress_pending
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&id)
            {
                let mut pending_state = pending.lock().unwrap_or_else(|e| e.into_inner());
                pending_state.cancelled = true;
                pending_state.scheduled = false;
            }
            let old = host
                .ui_state
                .progress_dialogs
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&id);
            if let Some(old) = old {
                let _ = api::call_void(env, &old.dialog, "android/app/Dialog", "dismiss", "()V", &[]);
            }
        }
        let view = dialog_column(env, host)?;
        let label_view = make_label(env, host, &label, 14.0)?;
        let label_params = wrap_params(env)?;
        api::add_view(env, &view, &label_view, Some(&label_params))?;
        let style_attr = get_static_field(env, "android/R$attr", "progressBarStyleHorizontal", "I")
            .and_then(ret_int)?;
        let bar = new_object(
            env,
            "android/widget/ProgressBar",
            "(Landroid/content/Context;Landroid/util/AttributeSet;I)V",
            &[
                JValue::Object(host.activity.as_obj()),
                JValue::Object(&JObject::null()),
                JValue::Int(style_attr),
            ],
        )?;
        api::set_content_description(env, &bar, "Progress")?;
        api::call_void(env, &bar, "android/widget/ProgressBar", "setMax", "(I)V", &[JValue::Int(1000)])?;
        let initial_progress = (progress_fraction(min, max, min) * 1000.0).round() as i32;
        api::call_void(env, &bar, "android/widget/ProgressBar", "setProgress", "(I)V", &[JValue::Int(initial_progress.clamp(0, 1000))])?;
        let bar_params = new_object(
            env,
            "android/widget/LinearLayout$LayoutParams",
            "(II)V",
            &[JValue::Int(-1), JValue::Int(dp(host, 12.0))],
        )?;
        set_field(env, &bar_params, "android/view/ViewGroup$MarginLayoutParams", "topMargin", "I", JValue::Int(dp(host, 12.0)))?;
        api::add_view(env, &view, &bar, Some(&bar_params))?;
        let builder = new_builder(env, host)?;
        if !title.is_empty() {
            builder_set_title(env, &builder, &title)?;
        }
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
        api::call_void(env, &dialog, "android/app/Dialog", "setCancelable", "(Z)V", &[JValue::Bool(bool_arg(cancelable))])?;
        api::call_void(env, &dialog, "android/app/Dialog", "setCanceledOnTouchOutside", "(Z)V", &[JValue::Bool(0)])?;
        let key = new_dialog_key();
        let cancel_listener_cb = register_cb(host, &bag, move |env, host, _i, _l, _d, _t| {
            mark_progress_cancelled(env, host, id);
        });
        let cancel_listener = api::listener_dialog_cancel(env, host, cancel_listener_cb)?;
        api::call_void(
            env,
            &dialog,
            "android/app/Dialog",
            "setOnCancelListener",
            "(Landroid/content/DialogInterface$OnCancelListener;)V",
            &[JValue::Object(&cancel_listener)],
        )?;
        let dismiss_cb = register_cb(host, &bag, {
            let bag = Arc::clone(&bag);
            move |env, host, _i, _l, _d, _t| {
                let closed = host
                    .ui_state
                    .progress_dialogs
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .get(&id)
                    .map(|entry| entry.closed)
                    .unwrap_or(true);
                if !closed {
                    mark_progress_cancelled(env, host, id);
                }
                if let Some(pending) = host
                    .ui_state
                    .progress_pending
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&id)
                {
                    let mut pending_state = pending.lock().unwrap_or_else(|e| e.into_inner());
                    pending_state.cancelled = true;
                    pending_state.scheduled = false;
                }
                host.ui_state
                    .active_dialogs
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&key);
                cleanup_bag(host, &bag);
            }
        });
        let dismiss_listener = api::listener_dialog_dismiss(env, host, dismiss_cb)?;
        api::call_void(
            env,
            &dialog,
            "android/app/Dialog",
            "setOnDismissListener",
            "(Landroid/content/DialogInterface$OnDismissListener;)V",
            &[JValue::Object(&dismiss_listener)],
        )?;
        host.ui_state
            .progress_dialogs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(
                id,
                ProgressUiState {
                    dialog: dialog_global.clone(),
                    bar: bar_global,
                    label: label_global,
                    min,
                    max,
                    cancelable,
                    cancelled: false,
                    cancel_notified: false,
                    closed: false,
                },
            );
        host.ui_state
            .active_dialogs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key, dialog_global.clone());
        if api::call_void(env, &dialog, "android/app/Dialog", "show", "()V", &[]).is_err() {
            host.ui_state
                .progress_dialogs
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&id);
            host.ui_state
                .active_dialogs
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&key);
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
        let progress = host
            .ui_state
            .progress_dialogs
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        progress.get(&id).map(|entry| {
            (
                entry.bar.clone(),
                entry.label.clone(),
                entry.min,
                entry.max,
            )
        })
    };
    let Some((bar, label_view, min, max)) = snapshot else {
        return;
    };
    let clamped = if min <= max {
        value.max(min).min(max)
    } else {
        value
    };
    let progress = (progress_fraction(min, max, clamped) * 1000.0).round() as i32;
    let bounded = progress.clamp(0, 1000);
    let current = api::call_i32(env, &bar, "android/widget/ProgressBar", "getProgress", "()I", &[]).unwrap_or(-1);
    if current != bounded {
        let _ = api::call_void(
            env,
            &bar,
            "android/widget/ProgressBar",
            "setProgress",
            "(I)V",
            &[JValue::Int(bounded)],
        );
    }
    if !label.is_empty() {
        let current_label = api::get_text(env, &label_view);
        if current_label != label {
            let _ = api::set_text(env, &label_view, label);
        }
    }
}

pub(super) fn set_progress_value(host: &HostRuntime, id: u64, value: i64, label: &str) {
    let active = host
        .ui_state
        .progress_dialogs
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&id)
        .is_some_and(|entry| !entry.closed);
    if !active {
        if let Some(pending) = host
            .ui_state
            .progress_pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&id)
        {
            let mut state = pending.lock().unwrap_or_else(|e| e.into_inner());
            state.cancelled = true;
            state.scheduled = false;
        }
        return;
    }
    let pending = {
        let mut map = host
            .ui_state
            .progress_pending
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let entry = map.entry(id).or_insert_with(|| {
            Arc::new(Mutex::new(ProgressPending {
                value: 0,
                label: String::new(),
                value_dirty: false,
                label_dirty: false,
                has_applied: false,
                last_value: 0,
                last_label: String::new(),
                scheduled: false,
                cancelled: false,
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
    let active = host
        .ui_state
        .progress_dialogs
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&id)
        .is_some_and(|entry| !entry.closed);
    if !active {
        {
            let mut state = pending.lock().unwrap_or_else(|e| e.into_inner());
            state.cancelled = true;
            state.scheduled = false;
        }
        let mut map = host
            .ui_state
            .progress_pending
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if map
            .get(&id)
            .is_some_and(|existing| Arc::ptr_eq(existing, pending))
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
        let should_apply = !state.has_applied
            || state.last_value != value
            || state.last_label != label;
        if should_apply {
            state.has_applied = true;
            state.last_value = value;
            state.last_label = label.clone();
        }
        let reschedule = state.value_dirty || state.label_dirty;
        if !reschedule {
            state.scheduled = false;
        }
        (should_apply, value, label, reschedule)
    };
    if should_apply {
        apply_progress_value_ui(env, host, id, value, &label);
    }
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
    {
        let mut map = host
            .ui_state
            .progress_pending
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(pending) = map.remove(&id) {
            let mut state = pending.lock().unwrap_or_else(|e| e.into_inner());
            state.cancelled = true;
        }
    }
    host.call_ui(move |env, host| {
        let entry = host
            .ui_state
            .progress_dialogs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&id);
        let Some(mut entry) = entry else {
            return Ok(false);
        };
        let was_cancelled = entry.cancelled;
        entry.closed = true;
        let _ = api::call_void(env, &entry.dialog, "android/app/Dialog", "dismiss", "()V", &[]);
        Ok(was_cancelled)
    })
}

pub(super) fn teardown_progress(host: &HostRuntime) {
    {
        let mut pending = host
            .ui_state
            .progress_pending
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        for (_, p) in pending.drain() {
            let mut state = p.lock().unwrap_or_else(|e| e.into_inner());
            state.cancelled = true;
            state.scheduled = false;
        }
    }
    let pending_close: Vec<GlobalRef> = {
        let mut progress = host
            .ui_state
            .progress_dialogs
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        progress
            .drain()
            .map(|(_, mut entry)| {
                entry.closed = true;
                entry.dialog
            })
            .collect()
    };
    if !pending_close.is_empty() {
        let _ = host.post_ui(move |env, _host| {
            for dialog in pending_close {
                let _ = api::call_void(env, &dialog, "android/app/Dialog", "dismiss", "()V", &[]);
            }
            Ok(())
        });
    }
}

pub(super) fn cancel_pending_progress(host: &HostRuntime, id: u64) {
    let mut map = host
        .ui_state
        .progress_pending
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if let Some(pending) = map.remove(&id) {
        let mut state = pending.lock().unwrap_or_else(|e| e.into_inner());
        state.cancelled = true;
    }
}
