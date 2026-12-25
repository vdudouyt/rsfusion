//! High-level wrappers around the Android framework APIs used by the Rust
//! widget/dialog implementations. All functions take a live `JNIEnv` and must
//! run on the Java UI thread (inside a UI task or synchronous UI callback).

use super::bridge::HostRuntime;
use super::support::{guard_if, if_err, when};
use super::jni_support::*;
use super::theme;
use jni::objects::{JObject, JValue};
use jni::JNIEnv;
use std::sync::OnceLock;

// Compact Android-local JNI call macros. They expand to the safe wrappers
// below and keep cached-id lookup/exception behavior identical while removing
// repeated multiline call boilerplate at call sites.
macro_rules! j_void {
    ($env:expr, $obj:expr, $class:expr, $name:expr, $sig:expr, $args:expr $(,)?) => {
        $crate::ports::android::android_api::call_void($env, $obj, $class, $name, $sig, $args)
    };
}
macro_rules! j_obj {
    ($env:expr, $obj:expr, $class:expr, $name:expr, $sig:expr, $args:expr $(,)?) => {
        $crate::ports::android::android_api::call_obj($env, $obj, $class, $name, $sig, $args)
    };
}
macro_rules! j_i32 {
    ($env:expr, $obj:expr, $class:expr, $name:expr, $sig:expr, $args:expr $(,)?) => {
        $crate::ports::android::android_api::call_i32($env, $obj, $class, $name, $sig, $args)
    };
}
macro_rules! j_bool {
    ($env:expr, $obj:expr, $class:expr, $name:expr, $sig:expr, $args:expr $(,)?) => {
        $crate::ports::android::android_api::call_bool($env, $obj, $class, $name, $sig, $args)
    };
}
macro_rules! j_ignore {
    ($env:expr, $obj:expr, $class:expr, $name:expr, $sig:expr, $args:expr $(,)?) => {
        $crate::ports::android::android_api::call_ignore($env, $obj, $class, $name, $sig, $args)
    };
}
pub(crate) use {j_bool, j_i32, j_ignore, j_obj, j_void};

pub(super) const VIEW_VISIBLE: i32 = 0;
pub(super) const VIEW_INVISIBLE: i32 = 4;
pub(super) const VIEW_GONE: i32 = 8;


pub(super) fn new_view<'local>(env: &mut JNIEnv<'local>, class: &'static str, host: &HostRuntime,
) -> Result<JObject<'local>, String> {
    jnew!(env, class, "(Landroid/content/Context;)V", &[JValue::Object(host.activity.as_obj())])
}


pub(super) fn call_obj<'local>(env: &mut JNIEnv<'local>, obj: &JObject<'_>, class: &'static str, name: &'static str,
    sig: &'static str, args: &[JValue]) -> Result<JObject<'local>, String> {
    ret_object(jcall!(env, obj, class, name, sig, args)?)
}

macro_rules! jni_calls {
    ($(fn $name:ident() -> $ret:ty => $mapper:ident),* $(,)?) => {
        $(pub(super) fn $name(env: &mut JNIEnv, obj: &JObject<'_>, class: &'static str, name: &'static str,
            sig: &'static str, args: &[JValue]) -> Result<$ret, String> {
            $mapper(jcall!(env, obj, class, name, sig, args)?)
        })*
    };
}
jni_calls! {
    fn call_void() -> () => ret_void,
    fn call_i32() -> i32 => ret_int,
    fn call_bool() -> bool => ret_bool,
    fn call_f32() -> f32 => ret_float,
}
pub(super) fn call_ignore(env: &mut JNIEnv, obj: &JObject<'_>, class: &'static str, name: &'static str,
    sig: &'static str, args: &[JValue]) -> Result<(), String> {
    let _ = jcall!(env, obj, class, name, sig, args)?;
    Ok(())
}

pub(super) fn gravity(env: &mut JNIEnv, name: &'static str) -> i32 {
    jget_static!(env, "android/view/Gravity", name, "I").and_then(ret_int).unwrap_or(0)
}

pub(super) fn sdk_int(env: &mut JNIEnv) -> i32 {
    static SDK: OnceLock<i32> = OnceLock::new();
    *SDK.get_or_init(|| {
        jget_static!(env, "android/os/Build$VERSION", "SDK_INT", "I").and_then(ret_int).unwrap_or(0)
    })
}

pub(super) fn set_gravity(env: &mut JNIEnv, view: &JObject<'_>, class: &'static str, value: i32) -> Result<(), String> {
    j_void!(env, view, class, "setGravity", "(I)V", &[JValue::Int(value)])
}

pub(super) fn set_padding(env: &mut JNIEnv, view: &JObject<'_>, left: i32, top: i32, right: i32, bottom: i32,
) -> Result<(), String> {
    j_void!(env, view, "android/view/View",
        "setPadding", "(IIII)V", &[JValue::Int(left), JValue::Int(top), JValue::Int(right), JValue::Int(bottom), ])
}

pub(super) fn set_visibility(env: &mut JNIEnv, view: &JObject<'_>, visibility: i32) -> Result<(), String> {
    j_void!(env, view, "android/view/View", "setVisibility", "(I)V", &[JValue::Int(visibility)])
}

pub(super) fn set_enabled_recursive(env: &mut JNIEnv, view: &JObject<'_>, enabled: bool) -> Result<(), String> {
    j_void!(env, view, "android/view/View", "setEnabled", "(Z)V", &[JValue::Bool(bool_arg(enabled))])?;
    if class_is(env, view, "android/view/ViewGroup") {
        let count = j_i32!(env, view, "android/view/ViewGroup", "getChildCount", "()I", &[])?;
        for index in 0..count {
            let child = j_obj!(env, view, "android/view/ViewGroup",
                "getChildAt", "(I)Landroid/view/View;", &[JValue::Int(index)])?;
            if !child.is_null() && !class_is(env, &child, "dev/rsfusion/android/host/NativeCanvasView")
            {
                let _ = set_enabled_recursive(env, &child, enabled);
            }
        }
    }
    Ok(())
}

pub(super) fn set_background_color(env: &mut JNIEnv, view: &JObject<'_>, color: i32) -> Result<(), String> {
    j_void!(env, view, "android/view/View", "setBackgroundColor", "(I)V", &[JValue::Int(color)])
}

pub(super) fn set_background_drawable(env: &mut JNIEnv, view: &JObject<'_>, drawable: Option<&JObject<'_>>,
) -> Result<(), String> {
    match drawable {
        Some(drawable) => j_void!(env, view, "android/view/View",
            "setBackground", "(Landroid/graphics/drawable/Drawable;)V", &[JValue::Object(drawable)]),
        None => j_void!(env, view, "android/view/View",
            "setBackground", "(Landroid/graphics/drawable/Drawable;)V", &[JValue::Object(&JObject::null())]),
    }
}

pub(super) fn set_text_color(env: &mut JNIEnv, view: &JObject<'_>, color: i32) -> Result<(), String> {
    j_void!(env, view, "android/widget/TextView", "setTextColor", "(I)V", &[JValue::Int(color)])
}

pub(super) fn set_text(env: &mut JNIEnv, view: &JObject<'_>, text: &str) -> Result<(), String> {
        let obj: JObject = jobj_string(env, text)?;
    j_void!(env, view, "android/widget/TextView", "setText", "(Ljava/lang/CharSequence;)V", &[JValue::Object(&obj)])
}

pub(super) fn get_text(env: &mut JNIEnv, view: &JObject<'_>) -> String {
    j_obj!(env, view, "android/widget/TextView", "getText", "()Ljava/lang/CharSequence;", &[]).ok()
    .and_then(|obj| to_string(env, &obj)).unwrap_or_default()
}

pub(super) fn set_content_description(env: &mut JNIEnv, view: &JObject<'_>, text: &str) -> Result<(), String> {
        let obj: JObject = jobj_string(env, text)?;
    j_void!(env, view, "android/view/View",
        "setContentDescription", "(Ljava/lang/CharSequence;)V", &[JValue::Object(&obj)])
}

pub(super) fn set_layout_params_frame(env: &mut JNIEnv, view: &JObject<'_>, width: i32, height: i32, left_margin: i32,
    top_margin: i32, gravity_value: i32) -> Result<(), String> {
    let params = jnew!(env, "android/widget/FrameLayout$LayoutParams",
        "(III)V", &[JValue::Int(width), JValue::Int(height), JValue::Int(gravity_value), ])?;
    jset_field!(env, &params, "android/view/ViewGroup$MarginLayoutParams", "leftMargin", "I", JValue::Int(left_margin))?;
    jset_field!(env, &params, "android/view/ViewGroup$MarginLayoutParams", "topMargin", "I", JValue::Int(top_margin))?;
    j_void!(env, view, "android/view/View",
        "setLayoutParams", "(Landroid/view/ViewGroup$LayoutParams;)V", &[JValue::Object(&params)])
}

pub(super) fn set_geometry_in_parent(env: &mut JNIEnv, view: &JObject<'_>, x: i32, y: i32, width: i32, height: i32,
) -> Result<(), String> {
    let top_left = gravity(env, "TOP") | gravity(env, "LEFT");
    set_layout_params_frame(env, view, width.max(0), height.max(0), x, y, top_left)?;
    j_void!(env, view, "android/view/View",
        "measure", "(II)V", &[JValue::Int(android_measure_spec(width.max(0), ANDROID_EXACTLY)), JValue::Int(android_measure_spec(height.max(0), ANDROID_EXACTLY)), ])?;
    j_void!(env, view, "android/view/View",
        "layout", "(IIII)V", &[JValue::Int(x), JValue::Int(y), JValue::Int(x.saturating_add(width.max(0))), JValue::Int(y.saturating_add(height.max(0))), ])
}

pub(super) const ANDROID_UNSPECIFIED: i32 = 0;
pub(super) const ANDROID_EXACTLY: i32 = 0x4000_0000;
pub(super) const ANDROID_AT_MOST: i32 = 0x8000_0000u32 as i32;

pub(super) fn android_measure_spec(size: i32, mode: i32) -> i32 {
    (size & 0x3fff_ffff) | (mode & (0xc000_0000u32 as i32))
}

pub(super) fn add_view(env: &mut JNIEnv, parent: &JObject<'_>, child: &JObject<'_>, params: Option<&JObject<'_>>,
) -> Result<(), String> {
    match params {
        Some(params) => j_void!(env, parent, "android/view/ViewGroup",
            "addView", "(Landroid/view/View;Landroid/view/ViewGroup$LayoutParams;)V", &[JValue::Object(child), JValue::Object(params)]),
        None => j_void!(env, parent, "android/view/ViewGroup",
            "addView", "(Landroid/view/View;)V", &[JValue::Object(child)]),
    }
}

pub(super) fn remove_from_parent(env: &mut JNIEnv, view: &JObject<'_>) -> Result<(), String> {
    let parent = j_obj!(env, view, "android/view/View", "getParent", "()Landroid/view/ViewParent;", &[])?;
    guard_if!(parent.is_null(), Ok(()));
    if class_is(env, &parent, "android/view/ViewGroup") {
        j_void!(env, &parent, "android/view/ViewGroup", "removeView", "(Landroid/view/View;)V", &[JValue::Object(view)])?;
    }
    Ok(())
}




pub(super) fn set_minimum_size(env: &mut JNIEnv, view: &JObject<'_>, min_width: i32, min_height: i32,
) -> Result<(), String> {
    j_void!(env, view, "android/view/View", "setMinimumWidth", "(I)V", &[JValue::Int(min_width)])?;
    j_void!(env, view, "android/view/View", "setMinimumHeight", "(I)V", &[JValue::Int(min_height)])?;
    if class_is(env, view, "android/widget/TextView") {
        let _ = j_void!(env, view, "android/widget/TextView", "setMinWidth", "(I)V", &[JValue::Int(min_width)]);
        let _ = j_void!(env, view, "android/widget/TextView", "setMinHeight", "(I)V", &[JValue::Int(min_height)]);
    }
    Ok(())
}

// ---- Listener factory helpers (generic Java adapters) ----------------------

const HOST_CLASS: &str = "dev/rsfusion/android/host/AndroidHost";

pub(super) fn new_color_adapter<'local>(env: &mut JNIEnv<'local>, host: &HostRuntime, layout_id: i32, items: &[String],
) -> Result<JObject<'local>, String> {
    let array = string_array(env, items)?;
    j_obj!(env, host.ui.as_obj(), HOST_CLASS, "newColorArrayAdapter",
        "(I[Ljava/lang/String;I)Ldev/rsfusion/android/host/AndroidHost$ColorArrayAdapter;",
        &[JValue::Int(layout_id), JValue::Object(&array), JValue::Int(host.android_theme.foreground)])
}

pub(super) fn activity_alive(env: &mut JNIEnv, host: &HostRuntime) -> bool {
    let activity = host.activity.as_obj();
    !j_bool!(env, activity, "android/app/Activity", "isFinishing", "()Z", &[]).unwrap_or(false)
        && !j_bool!(env, activity, "android/app/Activity", "isDestroyed", "()Z", &[]).unwrap_or(false)
}

macro_rules! listener_factories {
    ($(fn $name:ident($arg:ident) -> $method:literal, $sig:literal;)*) => {
        $(pub(super) fn $name<'local>(env: &mut JNIEnv<'local>, host: &HostRuntime, $arg: u64,
            ) -> Result<JObject<'local>, String> {
                j_obj!(env, host.ui.as_obj(), HOST_CLASS, $method, $sig, &[JValue::Long($arg as i64)])
            }
        )*
    };
}

listener_factories! {
    fn listener_click(id) -> "clickListener", "(J)Landroid/view/View$OnClickListener;";
    fn listener_ui_long_click(callback_id) -> "uiLongClickListener", "(J)Landroid/view/View$OnLongClickListener;";
    fn listener_text_watcher(id) -> "textWatcher", "(J)Landroid/text/TextWatcher;";
    fn listener_html_text_watcher(id) -> "htmlTextWatcher", "(J)Landroid/text/TextWatcher;";
    fn listener_focus(id) -> "focusListener", "(J)Landroid/view/View$OnFocusChangeListener;";
    fn listener_checked(id) -> "checkedListener", "(J)Landroid/widget/CompoundButton$OnCheckedChangeListener;";
    fn listener_ui_checked(callback_id) -> "uiCheckedListener", "(J)Landroid/widget/CompoundButton$OnCheckedChangeListener;";
    fn listener_slider(id) -> "sliderListener", "(J)Landroid/widget/SeekBar$OnSeekBarChangeListener;";
    fn listener_ui_seek(callback_id) -> "uiSeekListener", "(J)Landroid/widget/SeekBar$OnSeekBarChangeListener;";
    fn listener_item_selected(id) -> "itemSelectedListener", "(J)Landroid/widget/AdapterView$OnItemSelectedListener;";
    fn listener_ui_item_selected(callback_id) -> "uiItemSelectedListener", "(J)Landroid/widget/AdapterView$OnItemSelectedListener;";
    fn listener_list_click(id) -> "listItemClickListener", "(J)Landroid/widget/AdapterView$OnItemClickListener;";
    fn listener_editor_action(id) -> "editorActionListener", "(J)Landroid/widget/TextView$OnEditorActionListener;";
    fn listener_ui_editor_done(callback_id) -> "uiEditorDoneListener", "(J)Landroid/widget/TextView$OnEditorActionListener;";
    fn listener_touch(id) -> "touchListener", "(J)Landroid/view/View$OnTouchListener;";
    fn listener_scroll(id) -> "scrollListener", "(J)Landroid/view/View$OnGenericMotionListener;";
    fn listener_dialog_click(callback_id) -> "dialogClickListener", "(J)Landroid/content/DialogInterface$OnClickListener;";
    fn listener_dialog_cancel(callback_id) -> "dialogCancelListener", "(J)Landroid/content/DialogInterface$OnCancelListener;";
    fn listener_dialog_dismiss(callback_id) -> "dialogDismissListener", "(J)Landroid/content/DialogInterface$OnDismissListener;";
    fn listener_date_set(callback_id) -> "dateSetListener", "(J)Landroid/app/DatePickerDialog$OnDateSetListener;";
    fn listener_time_set(callback_id) -> "timeSetListener", "(J)Landroid/app/TimePickerDialog$OnTimeSetListener;";
    fn listener_global_layout(callback_id) -> "uiGlobalLayoutListener", "(J)Landroid/view/ViewTreeObserver$OnGlobalLayoutListener;";
    fn listener_layout_change(callback_id) -> "uiLayoutChangeListener", "(J)Landroid/view/View$OnLayoutChangeListener;";
    fn listener_window_insets(callback_id) -> "uiWindowInsetsListener", "(J)Landroid/view/View$OnApplyWindowInsetsListener;";
    fn listener_runnable(callback_id) -> "uiRunnable", "(J)Ljava/lang/Runnable;";
    fn listener_menu_item_click(callback_id) -> "uiPopupMenuItemClickListener", "(J)Landroid/widget/PopupMenu$OnMenuItemClickListener;";
}

pub(super) fn listener_ui_click<'local>(env: &mut JNIEnv<'local>, host: &HostRuntime, callback_id: u64, tag: i32,
) -> Result<JObject<'local>, String> {
    j_obj!(env, host.ui.as_obj(), HOST_CLASS,
        "uiClickListener", "(JI)Landroid/view/View$OnClickListener;", &[JValue::Long(callback_id as i64), JValue::Int(tag)])
}

pub(super) fn listener_ui_text_watcher<'local>(env: &mut JNIEnv<'local>, host: &HostRuntime, callback_id: u64, tag: i32,
) -> Result<JObject<'local>, String> {
    j_obj!(env, host.ui.as_obj(), HOST_CLASS,
        "uiTextWatcher", "(JI)Landroid/text/TextWatcher;", &[JValue::Long(callback_id as i64), JValue::Int(tag)])
}

// ---- Text, paint, font helpers --------------------------------------------

pub(super) fn typeface<'local>(env: &mut JNIEnv<'local>, family: &str, bold: bool, italic: bool,
) -> Result<JObject<'local>, String> {
    theme::typeface_for(env, family, bold, italic)
}

pub(super) fn paint_with_font<'local>(env: &mut JNIEnv<'local>, host: &HostRuntime, family: &str, size_sp: f32,
    bold: bool, italic: bool, underline: bool) -> Result<JObject<'local>, String> {
    let paint = jnew!(env, "android/graphics/Paint", "(I)V", &[JValue::Int(1)])?;
    let tf = typeface(env, family, bold, italic)?;
    j_void!(env, &paint, "android/graphics/Paint",
        "setTypeface", "(Landroid/graphics/Typeface;)V", &[JValue::Object(&tf)])?;
    j_void!(env, &paint, "android/graphics/Paint",
        "setTextSize", "(F)V", &[JValue::Float(host.android_theme.resolved_text_size_px(size_sp))])?;
    j_void!(env, &paint, "android/graphics/Paint", "setUnderlineText", "(Z)V", &[JValue::Bool(bool_arg(underline))])?;
    Ok(paint)
}


pub(super) fn measure_text_px(env: &mut JNIEnv, host: &HostRuntime, family: &str, size_sp: f32, bold: bool,
    italic: bool, underline: bool, text: &str) -> Result<(i32, i32), String> {
    let paint = paint_with_font(env, host, family, size_sp, bold, italic, underline)?;
        let str_obj: JObject = jobj_string(env, text)?;
    let width = call_f32(env, &paint, "android/graphics/Paint", "measureText", "(Ljava/lang/String;)F",
        &[JValue::Object(&str_obj)])?;
    let metrics = j_obj!(env, &paint, "android/graphics/Paint",
        "getFontMetrics", "()Landroid/graphics/Paint$FontMetrics;", &[])?;
    let bottom = ret_float(jget_field!(env, &metrics, "android/graphics/Paint$FontMetrics", "bottom", "F")?)?;
    let top = ret_float(jget_field!(env, &metrics, "android/graphics/Paint$FontMetrics", "top", "F")?)?;
    let descent = ret_float(jget_field!(env, &metrics, "android/graphics/Paint$FontMetrics", "descent", "F")?)?;
    let ascent = ret_float(jget_field!(env, &metrics, "android/graphics/Paint$FontMetrics", "ascent", "F")?)?;
    let mut height = (bottom - top).ceil() as i32;
    when!(height <= 0, height = ((descent - ascent).ceil() as i32).max(1););
    Ok((width.max(0.0).ceil() as i32, height.max(1)))
}

pub(super) fn font_metrics_px(env: &mut JNIEnv, host: &HostRuntime, family: &str, size_sp: f32, bold: bool,
    italic: bool, underline: bool) -> Result<(i32, i32, i32), String> {
    let paint = paint_with_font(env, host, family, size_sp, bold, italic, underline)?;
    let metrics = j_obj!(env, &paint, "android/graphics/Paint",
        "getFontMetricsInt", "()Landroid/graphics/Paint$FontMetricsInt;", &[])?;
    let ascent_raw = ret_int(jget_field!(env, &metrics, "android/graphics/Paint$FontMetricsInt", "ascent", "I")?)?;
    let descent_raw = ret_int(jget_field!(env, &metrics, "android/graphics/Paint$FontMetricsInt", "descent", "I")?)?;
    let top = ret_int(jget_field!(env, &metrics, "android/graphics/Paint$FontMetricsInt", "top", "I")?)?;
    let bottom = ret_int(jget_field!(env, &metrics, "android/graphics/Paint$FontMetricsInt", "bottom", "I")?)?;
    let ascent = (-ascent_raw).max(0);
    let descent = descent_raw.max(0);
    let mut height = (bottom - top).max(1);
    when!(height < ascent + descent, height = ascent + descent;);
    Ok((height, ascent, descent))
}

pub(super) fn measure_button_px(env: &mut JNIEnv, host: &HostRuntime, text: &str, flat: bool,
) -> Result<(i32, i32), String> {
    let button = new_view(env, "android/widget/Button", host)?;
    j_void!(env, &button, "android/widget/Button", "setAllCaps", "(Z)V", &[JValue::Bool(0)])?;
    set_text(env, &button, text)?;
    when!(flat, set_background_drawable(env, &button, None)?;);
    j_void!(env, &button, "android/view/View", "measure", "(II)V", &[JValue::Int(0), JValue::Int(0)])?;
    let width = j_i32!(env, &button, "android/view/View", "getMeasuredWidth", "()I", &[])?;
    let height = j_i32!(env, &button, "android/view/View", "getMeasuredHeight", "()I", &[])?;
    Ok((width, height))
}

// ---- Platform services -----------------------------------------------------

fn context_service<'local>(env: &mut JNIEnv<'local>, host: &HostRuntime, name: &str,
) -> Result<Option<JObject<'local>>, String> {
    let service_obj: JObject = jobj_string(env, name)?;
    let manager = j_obj!(env, host.activity.as_obj(), "android/content/Context",
        "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &[JValue::Object(&service_obj)])?;
    Ok((!manager.is_null()).then_some(manager))
}

fn logged(what: &str, result: Result<(), String>) {
    if_err!(err = result, super::support::log_warn(&format!("{what} failed: {err}")););
}

pub(super) fn open_url(env: &mut JNIEnv, host: &HostRuntime, url: &str) {
    logged("openUrl", (|| -> Result<(), String> {
        let url_obj: JObject = jstring(env, url)?.into();
        let uri = ret_object(jcall_static!(env, "android/net/Uri",
            "parse", "(Ljava/lang/String;)Landroid/net/Uri;", &[JValue::Object(&url_obj)])?)?;
        let action_obj: JObject = jstring(env, "android.intent.action.VIEW")?.into();
        let intent = jnew!(env, "android/content/Intent",
            "(Ljava/lang/String;Landroid/net/Uri;)V", &[JValue::Object(&action_obj), JValue::Object(&uri)])?;
        j_void!(env, host.activity.as_obj(), "android/app/Activity",
            "startActivity", "(Landroid/content/Intent;)V", &[JValue::Object(&intent)])
    })());
}

pub(super) fn set_clipboard_text(env: &mut JNIEnv, host: &HostRuntime, text: &str) {
    logged("setClipboardText", (|| -> Result<(), String> {
        let Some(manager) = context_service(env, host, "clipboard")? else { return Ok(()); };
        let label_obj: JObject = jstring(env, "rsfusion")?.into();
        let text_obj: JObject = jstring(env, text)?.into();
        let clip = ret_object(jcall_static!(env, "android/content/ClipData",
            "newPlainText", "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Landroid/content/ClipData;",
            &[JValue::Object(&label_obj), JValue::Object(&text_obj)])?)?;
        j_void!(env, &manager, "android/content/ClipboardManager",
            "setPrimaryClip", "(Landroid/content/ClipData;)V", &[JValue::Object(&clip)])
    })());
}

pub(super) fn get_clipboard_text(env: &mut JNIEnv, host: &HostRuntime) -> Option<String> {
    let manager = context_service(env, host, "clipboard").unwrap_or_else(|err| {
        super::support::log_warn(&format!("getClipboardText failed: {err}"));
        None
    })?;
    guard_if!(!j_bool!(env, &manager, "android/content/ClipboardManager", "hasPrimaryClip", "()Z", &[]).ok()?, None);
    let clip = j_obj!(env, &manager, "android/content/ClipboardManager",
        "getPrimaryClip", "()Landroid/content/ClipData;", &[]).ok()?;
    guard_if!(clip.is_null(), None);
    let count = j_i32!(env, &clip, "android/content/ClipData", "getItemCount", "()I", &[]).ok()?;
    guard_if!(count <= 0, None);
    let item = j_obj!(env, &clip, "android/content/ClipData",
        "getItemAt", "(I)Landroid/content/ClipData$Item;", &[JValue::Int(0)]).ok()?;
    let text = j_obj!(env, &item, "android/content/ClipData$Item",
        "coerceToText", "(Landroid/content/Context;)Ljava/lang/CharSequence;", &[JValue::Object(host.activity.as_obj())])
    .ok()?;
    to_string(env, &text)
}

fn soft_keyboard(env: &mut JNIEnv, host: &HostRuntime, view: &JObject<'_>, show: bool) {
    let what = if show { "showSoftKeyboard" } else { "hideSoftKeyboard" };
    logged(what, (|| -> Result<(), String> {
        let Some(imm) = context_service(env, host, "input_method")? else { return Ok(()); };
        if show {
            j_ignore!(env, &imm, "android/view/inputmethod/InputMethodManager",
                "showSoftInput", "(Landroid/view/View;I)Z", &[JValue::Object(view), JValue::Int(1)])
        } else {
            let token = j_obj!(env, view, "android/view/View", "getWindowToken", "()Landroid/os/IBinder;", &[])?;
            j_ignore!(env, &imm, "android/view/inputmethod/InputMethodManager",
                "hideSoftInputFromWindow", "(Landroid/os/IBinder;I)Z", &[JValue::Object(&token), JValue::Int(0)])
        }
    })());
}

pub(super) fn hide_soft_keyboard(env: &mut JNIEnv, host: &HostRuntime, view: &JObject<'_>) {
    soft_keyboard(env, host, view, false);
}

pub(super) fn show_soft_keyboard(env: &mut JNIEnv, host: &HostRuntime, view: &JObject<'_>) {
    soft_keyboard(env, host, view, true);
}

// ---- Colors / drawables / bitmaps -----------------------------------------

pub(super) fn argb_rgb(r: u8, g: u8, b: u8) -> i32 {
    (0xFF00_0000u32 | ((r as u32) << 16) | ((g as u32) << 8) | b as u32) as i32
}

pub(super) fn color_from_rgb(r: i32, g: i32, b: i32) -> i32 {
    let clamp = |v: i32| v.max(0).min(255) as u32;
    (0xFF00_0000u32 | (clamp(r) << 16) | (clamp(g) << 8) | clamp(b)) as i32
}


pub(super) fn color_red(color: i32) -> i32 { (((color as u32) >> 16) & 0xff) as i32 }

pub(super) fn color_green(color: i32) -> i32 { (((color as u32) >> 8) & 0xff) as i32 }

pub(super) fn color_blue(color: i32) -> i32 { ((color as u32) & 0xff) as i32 }

pub(super) fn blend_color(background: i32, foreground: i32, t: f32) -> i32 {
    let t = t.max(0.0).min(1.0);
    let mix = |b: i32, f: i32| (b as f32 * (1.0 - t) + f as f32 * t).round() as i32;
    color_from_rgb(mix(color_red(background), color_red(foreground)),
        mix(color_green(background), color_green(foreground)), mix(color_blue(background), color_blue(foreground)))
}


pub(super) fn view_get_i32(env: &mut JNIEnv, view: &JObject<'_>, method: &'static str) -> Result<i32, String> {
    j_i32!(env, view, "android/view/View", method, "()I", &[])
}

pub(super) fn view_get_f32(env: &mut JNIEnv, view: &JObject<'_>, method: &'static str) -> Result<f32, String> {
    call_f32(env, view, "android/view/View", method, "()F", &[])
}

pub(super) fn view_get_bool(env: &mut JNIEnv, view: &JObject<'_>, method: &'static str) -> Result<bool, String> {
    j_bool!(env, view, "android/view/View", method, "()Z", &[])
}

pub(super) fn view_get_obj<'local>(env: &mut JNIEnv<'local>, view: &JObject<'_>, method: &'static str,
    sig: &'static str) -> Result<JObject<'local>, String> {
    j_obj!(env, view, "android/view/View", method, sig, &[])
}

pub(super) fn view_set_bool(env: &mut JNIEnv, view: &JObject<'_>, method: &'static str, value: bool,
) -> Result<(), String> {
    j_void!(env, view, "android/view/View", method, "(Z)V", &[JValue::Bool(bool_arg(value))])
}

pub(super) fn view_set_i32(env: &mut JNIEnv, view: &JObject<'_>, method: &'static str, value: i32,
) -> Result<(), String> {
    j_void!(env, view, "android/view/View", method, "(I)V", &[JValue::Int(value)])
}

pub(super) fn view_set_f32(env: &mut JNIEnv, view: &JObject<'_>, method: &'static str, value: f32,
) -> Result<(), String> {
    j_void!(env, view, "android/view/View", method, "(F)V", &[JValue::Float(value)])
}

pub(super) fn clone_drawable_with_resources<'local>(env: &mut JNIEnv<'local>, drawable: &JObject<'_>,
    resources: &JObject<'_>) -> Result<Option<JObject<'local>>, String> {
    guard_if!(drawable.is_null(), Ok(None));
    let state = j_obj!(env, drawable, "android/graphics/drawable/Drawable",
        "getConstantState", "()Landroid/graphics/drawable/Drawable$ConstantState;", &[])?;
    guard_if!(state.is_null(), Ok(Some(env.new_local_ref(drawable).map_err(|e| format!("new_local_ref: {e}"))?)));
    let new_drawable = j_obj!(env, &state, "android/graphics/drawable/Drawable$ConstantState",
        "newDrawable", "(Landroid/content/res/Resources;)Landroid/graphics/drawable/Drawable;", &[JValue::Object(resources)])?;
    guard_if!(new_drawable.is_null(), Ok(None));
    let _ = j_obj!(env, &new_drawable, "android/graphics/drawable/Drawable",
        "mutate", "()Landroid/graphics/drawable/Drawable;", &[]);
    Ok(Some(new_drawable))
}

pub(super) fn decode_bitmap<'local>(env: &mut JNIEnv<'local>, bytes: &[u8]) -> Result<Option<JObject<'local>>, String> {
    guard_if!(bytes.is_empty(), Ok(None));
    let array = byte_array(env, bytes)?;
    let bitmap = jcall_static!(env, "android/graphics/BitmapFactory",
        "decodeByteArray", "([BII)Landroid/graphics/Bitmap;", &[JValue::Object(&array), JValue::Int(0), JValue::Int(bytes.len() as i32)])?;
    let bitmap = ret_object(bitmap)?;
    if bitmap.is_null() { Ok(None) } else { Ok(Some(bitmap)) }
}

pub(super) fn scale_bitmap<'local>(env: &mut JNIEnv<'local>, bitmap: &JObject<'_>, width: i32, height: i32,
) -> Result<JObject<'local>, String> {
    ret_object(jcall_static!(env, "android/graphics/Bitmap",
        "createScaledBitmap", "(Landroid/graphics/Bitmap;IIZ)Landroid/graphics/Bitmap;", &[JValue::Object(bitmap), JValue::Int(width), JValue::Int(height), JValue::Bool(1), ])?)
}

pub(super) fn bitmap_size(env: &mut JNIEnv, bitmap: &JObject<'_>) -> (i32, i32) {
    let w = j_i32!(env, bitmap, "android/graphics/Bitmap", "getWidth", "()I", &[]).unwrap_or(0);
    let h = j_i32!(env, bitmap, "android/graphics/Bitmap", "getHeight", "()I", &[]).unwrap_or(0);
    (w, h)
}

pub(super) fn recycle_bitmap(env: &mut JNIEnv, bitmap: &JObject<'_>) {
    guard_if!(bitmap.is_null());
    let recycled = j_bool!(env, bitmap, "android/graphics/Bitmap", "isRecycled", "()Z", &[]).unwrap_or(true);
    when!(!recycled, let _ = j_void!(env, bitmap, "android/graphics/Bitmap", "recycle", "()V", &[]););
}

pub(super) fn dp(host: &HostRuntime, value: f32) -> i32 { (value * host.density).round() as i32 }

pub(super) fn wrap_params<'local>(env: &mut JNIEnv<'local>) -> Result<JObject<'local>, String> {
    jnew!(env, "android/widget/LinearLayout$LayoutParams", "(II)V", &[JValue::Int(-1), JValue::Int(-2)])
}

pub(super) fn linear_params<'local>(env: &mut JNIEnv<'local>, width: i32, height: i32, weight: f32,
) -> Result<JObject<'local>, String> {
    if weight > 0.0 {
        jnew!(env, "android/widget/LinearLayout$LayoutParams", "(IIF)V",
            &[JValue::Int(width), JValue::Int(height), JValue::Float(weight)])
    } else {
        jnew!(env, "android/widget/LinearLayout$LayoutParams", "(II)V", &[JValue::Int(width), JValue::Int(height)])
    }
}

pub(super) fn frame_params<'local>(env: &mut JNIEnv<'local>, width: i32, height: i32, gravity_value: i32,
) -> Result<JObject<'local>, String> {
    jnew!(env, "android/widget/FrameLayout$LayoutParams", "(III)V",
        &[JValue::Int(width), JValue::Int(height), JValue::Int(gravity_value)])
}

pub(super) fn make_linear<'local>(env: &mut JNIEnv<'local>, host: &HostRuntime, vertical: bool,
    center_vertical: bool) -> Result<JObject<'local>, String> {
    let view = new_view(env, "android/widget/LinearLayout", host)?;
    j_void!(env, &view, "android/widget/LinearLayout", "setOrientation", "(I)V",
        &[JValue::Int(if vertical { 1 } else { 0 })])?;
    if center_vertical {
        let gravity = gravity(env, "CENTER_VERTICAL");
        j_void!(env, &view, "android/widget/LinearLayout", "setGravity", "(I)V", &[JValue::Int(gravity)])?;
    }
    Ok(view)
}

pub(super) fn clipped_frame<'local>(env: &mut JNIEnv<'local>, host: &HostRuntime) -> Result<JObject<'local>, String> {
    let view = new_view(env, "android/widget/FrameLayout", host)?;
    clip_both(env, &view)?;
    Ok(view)
}

pub(super) fn clip_both(env: &mut JNIEnv, view: &JObject<'_>) -> Result<(), String> {
    j_void!(env, view, "android/view/ViewGroup", "setClipChildren", "(Z)V", &[JValue::Bool(1)])?;
    j_void!(env, view, "android/view/ViewGroup", "setClipToPadding", "(Z)V", &[JValue::Bool(1)])
}

pub(super) fn add_linear(env: &mut JNIEnv, parent: &JObject<'_>, child: &JObject<'_>, width: i32, height: i32,
    weight: f32) -> Result<(), String> {
    let params = linear_params(env, width, height, weight)?;
    add_view(env, parent, child, Some(&params))
}

pub(super) fn add_frame(env: &mut JNIEnv, parent: &JObject<'_>, child: &JObject<'_>, width: i32, height: i32,
) -> Result<(), String> {
    let params = jnew!(env, "android/widget/FrameLayout$LayoutParams", "(II)V",
        &[JValue::Int(width), JValue::Int(height)])?;
    add_view(env, parent, child, Some(&params))
}

pub(super) fn add_frame_gravity(env: &mut JNIEnv, parent: &JObject<'_>, child: &JObject<'_>, width: i32,
    height: i32, gravity_value: i32) -> Result<(), String> {
    let params = frame_params(env, width, height, gravity_value)?;
    add_view(env, parent, child, Some(&params))
}

pub(super) fn add_linear_spaced(env: &mut JNIEnv, parent: &JObject<'_>, child: &JObject<'_>, width: i32,
    height: i32, weight: f32, top: i32, bottom: i32) -> Result<(), String> {
    let params = linear_params(env, width, height, weight)?;
    jset_field!(env, &params, "android/view/ViewGroup$MarginLayoutParams", "topMargin", "I", JValue::Int(top))?;
    jset_field!(env, &params, "android/view/ViewGroup$MarginLayoutParams", "bottomMargin", "I", JValue::Int(bottom))?;
    add_view(env, parent, child, Some(&params))
}

pub(super) fn top_left(env: &mut JNIEnv) -> i32 { gravity(env, "TOP") | gravity(env, "LEFT") }

pub(super) fn add_frame_origin(env: &mut JNIEnv, parent: &JObject<'_>, child: &JObject<'_>) -> Result<(), String> {
    let gravity_value = top_left(env);
    add_frame_gravity(env, parent, child, 0, 0, gravity_value)
}

pub(super) fn add_wrapped(env: &mut JNIEnv, parent: &JObject<'_>, child: &JObject<'_>) -> Result<(), String> {
    let params = wrap_params(env)?;
    add_view(env, parent, child, Some(&params))
}

pub(super) fn make_label<'local>(env: &mut JNIEnv<'local>, host: &HostRuntime, text: &str, size_sp: f32,
) -> Result<JObject<'local>, String> {
    let view = new_view(env, "android/widget/TextView", host)?;
    set_text(env, &view, text)?;
    set_text_color(env, &view, host.android_theme.foreground)?;
    j_void!(env, &view, "android/widget/TextView", "setTextSize", "(IF)V",
        &[JValue::Int(0), JValue::Float(host.android_theme.resolved_text_size_px(size_sp))])?;
    Ok(view)
}

pub(super) fn make_edit<'local>(env: &mut JNIEnv<'local>, host: &HostRuntime, initial: &str, input_type: i32,
) -> Result<JObject<'local>, String> {
    let field = new_view(env, "android/widget/EditText", host)?;
    j_void!(env, &field, "android/widget/TextView", "setSingleLine", "(Z)V", &[JValue::Bool(1)])?;
    j_void!(env, &field, "android/widget/TextView", "setInputType", "(I)V", &[JValue::Int(input_type)])?;
    j_void!(env, &field, "android/widget/TextView", "setImeOptions", "(I)V", &[JValue::Int(6)])?;
    set_text_color(env, &field, host.android_theme.foreground)?;
    j_void!(env, &field, "android/widget/TextView", "setHintTextColor", "(I)V",
        &[JValue::Int(host.android_theme.muted_foreground)])?;
    set_text(env, &field, initial)?;
    let end = initial.encode_utf16().count().min(i32::MAX as usize) as i32;
    j_void!(env, &field, "android/widget/EditText", "setSelection", "(I)V", &[JValue::Int(end)])?;
    Ok(field)
}

pub(super) fn make_checkbox<'local>(env: &mut JNIEnv<'local>, host: &HostRuntime, text: &str, checked: bool,
) -> Result<JObject<'local>, String> {
    let checkbox = new_view(env, "android/widget/CheckBox", host)?;
    set_text(env, &checkbox, text)?;
    set_text_color(env, &checkbox, host.android_theme.foreground)?;
    j_void!(env, &checkbox, "android/widget/CompoundButton", "setChecked", "(Z)V",&[JValue::Bool(bool_arg(checked))])?;
    Ok(checkbox)
}

pub(super) fn make_spinner<'local>(env: &mut JNIEnv<'local>, host: &HostRuntime, items: &[String],
) -> Result<JObject<'local>, String> {
    let spinner = new_view(env, "android/widget/Spinner", host)?;
    let layout_id = jget_static!(env, "android/R$layout", "simple_spinner_item", "I").and_then(ret_int)?;
    let dropdown_id = jget_static!(env, "android/R$layout", "simple_spinner_dropdown_item", "I").and_then(ret_int)?;
    let adapter = new_color_adapter(env, host, layout_id, items)?;
    j_void!(env, &adapter, "android/widget/ArrayAdapter", "setDropDownViewResource", "(I)V",
        &[JValue::Int(dropdown_id)])?;
    j_void!(env, &spinner, "android/widget/Spinner", "setAdapter", "(Landroid/widget/SpinnerAdapter;)V",
        &[JValue::Object(&adapter)])?;
    Ok(spinner)
}

