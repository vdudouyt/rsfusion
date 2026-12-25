//! High-level wrappers around the Android framework APIs used by the Rust
//! widget/dialog implementations. All functions take a live `JNIEnv` and must
//! run on the Java UI thread (inside a UI task or synchronous UI callback).

use super::bridge::HostRuntime;
use super::jni_support::*;
use super::theme;
use jni::objects::{JObject, JValue};
use jni::JNIEnv;
use std::sync::OnceLock;

pub(super) const VIEW_VISIBLE: i32 = 0;
pub(super) const VIEW_INVISIBLE: i32 = 4;
pub(super) const VIEW_GONE: i32 = 8;


pub(super) fn new_view<'local>(
    env: &mut JNIEnv<'local>,
    class: &'static str,
    host: &HostRuntime,
) -> Result<JObject<'local>, String> {
    new_object(
        env,
        class,
        "(Landroid/content/Context;)V",
        &[JValue::Object(host.activity.as_obj())],
    )
}


pub(super) fn call_obj<'local>(
    env: &mut JNIEnv<'local>,
    obj: &JObject<'_>,
    class: &'static str,
    name: &'static str,
    sig: &'static str,
    args: &[JValue],
) -> Result<JObject<'local>, String> {
    ret_object(call_method(env, obj, class, name, sig, args)?)
}

pub(super) fn call_void(
    env: &mut JNIEnv,
    obj: &JObject<'_>,
    class: &'static str,
    name: &'static str,
    sig: &'static str,
    args: &[JValue],
) -> Result<(), String> {
    ret_void(call_method(env, obj, class, name, sig, args)?)
}

/// Call a method whose return value is intentionally ignored (including
/// non-void builder/chaining methods).
pub(super) fn call_ignore(
    env: &mut JNIEnv,
    obj: &JObject<'_>,
    class: &'static str,
    name: &'static str,
    sig: &'static str,
    args: &[JValue],
) -> Result<(), String> {
    let _ = call_method(env, obj, class, name, sig, args)?;
    Ok(())
}

pub(super) fn call_i32(
    env: &mut JNIEnv,
    obj: &JObject<'_>,
    class: &'static str,
    name: &'static str,
    sig: &'static str,
    args: &[JValue],
) -> Result<i32, String> {
    ret_int(call_method(env, obj, class, name, sig, args)?)
}

pub(super) fn call_bool(
    env: &mut JNIEnv,
    obj: &JObject<'_>,
    class: &'static str,
    name: &'static str,
    sig: &'static str,
    args: &[JValue],
) -> Result<bool, String> {
    ret_bool(call_method(env, obj, class, name, sig, args)?)
}

pub(super) fn call_f32(
    env: &mut JNIEnv,
    obj: &JObject<'_>,
    class: &'static str,
    name: &'static str,
    sig: &'static str,
    args: &[JValue],
) -> Result<f32, String> {
    ret_float(call_method(env, obj, class, name, sig, args)?)
}

pub(super) fn gravity(env: &mut JNIEnv, name: &'static str) -> i32 {
    get_static_field(env, "android/view/Gravity", name, "I")
        .and_then(ret_int)
        .unwrap_or(0)
}

pub(super) fn sdk_int(env: &mut JNIEnv) -> i32 {
    static SDK: OnceLock<i32> = OnceLock::new();
    *SDK.get_or_init(|| {
        get_static_field(env, "android/os/Build$VERSION", "SDK_INT", "I")
            .and_then(ret_int)
            .unwrap_or(0)
    })
}

pub(super) fn set_gravity(
    env: &mut JNIEnv,
    view: &JObject<'_>,
    class: &'static str,
    value: i32,
) -> Result<(), String> {
    call_void(
        env,
        view,
        class,
        "setGravity",
        "(I)V",
        &[JValue::Int(value)],
    )
}

pub(super) fn set_padding(
    env: &mut JNIEnv,
    view: &JObject<'_>,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
) -> Result<(), String> {
    call_void(
        env,
        view,
        "android/view/View",
        "setPadding",
        "(IIII)V",
        &[
            JValue::Int(left),
            JValue::Int(top),
            JValue::Int(right),
            JValue::Int(bottom),
        ],
    )
}

pub(super) fn set_visibility(
    env: &mut JNIEnv,
    view: &JObject<'_>,
    visibility: i32,
) -> Result<(), String> {
    call_void(
        env,
        view,
        "android/view/View",
        "setVisibility",
        "(I)V",
        &[JValue::Int(visibility)],
    )
}

pub(super) fn set_enabled_recursive(
    env: &mut JNIEnv,
    view: &JObject<'_>,
    enabled: bool,
) -> Result<(), String> {
    call_void(
        env,
        view,
        "android/view/View",
        "setEnabled",
        "(Z)V",
        &[JValue::Bool(bool_arg(enabled))],
    )?;
    if class_is(env, view, "android/view/ViewGroup") {
        let count = call_i32(
            env,
            view,
            "android/view/ViewGroup",
            "getChildCount",
            "()I",
            &[],
        )?;
        for index in 0..count {
            let child = call_obj(
                env,
                view,
                "android/view/ViewGroup",
                "getChildAt",
                "(I)Landroid/view/View;",
                &[JValue::Int(index)],
            )?;
            if !child.is_null()
                && !class_is(env, &child, "dev/rsfusion/android/host/NativeCanvasView")
            {
                let _ = set_enabled_recursive(env, &child, enabled);
            }
        }
    }
    Ok(())
}

pub(super) fn set_background_color(
    env: &mut JNIEnv,
    view: &JObject<'_>,
    color: i32,
) -> Result<(), String> {
    call_void(
        env,
        view,
        "android/view/View",
        "setBackgroundColor",
        "(I)V",
        &[JValue::Int(color)],
    )
}

pub(super) fn set_background_drawable(
    env: &mut JNIEnv,
    view: &JObject<'_>,
    drawable: Option<&JObject<'_>>,
) -> Result<(), String> {
    match drawable {
        Some(drawable) => call_void(
            env,
            view,
            "android/view/View",
            "setBackground",
            "(Landroid/graphics/drawable/Drawable;)V",
            &[JValue::Object(drawable)],
        ),
        None => call_void(
            env,
            view,
            "android/view/View",
            "setBackground",
            "(Landroid/graphics/drawable/Drawable;)V",
            &[JValue::Object(&JObject::null())],
        ),
    }
}

pub(super) fn set_text_color(
    env: &mut JNIEnv,
    view: &JObject<'_>,
    color: i32,
) -> Result<(), String> {
    call_void(
        env,
        view,
        "android/widget/TextView",
        "setTextColor",
        "(I)V",
        &[JValue::Int(color)],
    )
}

pub(super) fn set_text(
    env: &mut JNIEnv,
    view: &JObject<'_>,
    text: &str,
) -> Result<(), String> {
    let value = jstring(env, text)?;
    let obj: JObject = value.into();
    call_void(
        env,
        view,
        "android/widget/TextView",
        "setText",
        "(Ljava/lang/CharSequence;)V",
        &[JValue::Object(&obj)],
    )
}

pub(super) fn get_text(env: &mut JNIEnv, view: &JObject<'_>) -> String {
    call_obj(
        env,
        view,
        "android/widget/TextView",
        "getText",
        "()Ljava/lang/CharSequence;",
        &[],
    )
    .ok()
    .and_then(|obj| to_string(env, &obj))
    .unwrap_or_default()
}

pub(super) fn set_content_description(
    env: &mut JNIEnv,
    view: &JObject<'_>,
    text: &str,
) -> Result<(), String> {
    let value = jstring(env, text)?;
    let obj: JObject = value.into();
    call_void(
        env,
        view,
        "android/view/View",
        "setContentDescription",
        "(Ljava/lang/CharSequence;)V",
        &[JValue::Object(&obj)],
    )
}

pub(super) fn set_layout_params_frame(
    env: &mut JNIEnv,
    view: &JObject<'_>,
    width: i32,
    height: i32,
    left_margin: i32,
    top_margin: i32,
    gravity_value: i32,
) -> Result<(), String> {
    let params = new_object(
        env,
        "android/widget/FrameLayout$LayoutParams",
        "(III)V",
        &[
            JValue::Int(width),
            JValue::Int(height),
            JValue::Int(gravity_value),
        ],
    )?;
    set_field(
        env,
        &params,
        "android/view/ViewGroup$MarginLayoutParams",
        "leftMargin",
        "I",
        JValue::Int(left_margin),
    )?;
    set_field(
        env,
        &params,
        "android/view/ViewGroup$MarginLayoutParams",
        "topMargin",
        "I",
        JValue::Int(top_margin),
    )?;
    call_void(
        env,
        view,
        "android/view/View",
        "setLayoutParams",
        "(Landroid/view/ViewGroup$LayoutParams;)V",
        &[JValue::Object(&params)],
    )
}

pub(super) fn set_geometry_in_parent(
    env: &mut JNIEnv,
    view: &JObject<'_>,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) -> Result<(), String> {
    let top_left = gravity(env, "TOP") | gravity(env, "LEFT");
    set_layout_params_frame(
        env,
        view,
        width.max(0),
        height.max(0),
        x,
        y,
        top_left,
    )?;
    call_void(
        env,
        view,
        "android/view/View",
        "measure",
        "(II)V",
        &[
            JValue::Int(android_measure_spec(width.max(0), ANDROID_EXACTLY)),
            JValue::Int(android_measure_spec(height.max(0), ANDROID_EXACTLY)),
        ],
    )?;
    call_void(
        env,
        view,
        "android/view/View",
        "layout",
        "(IIII)V",
        &[
            JValue::Int(x),
            JValue::Int(y),
            JValue::Int(x.saturating_add(width.max(0))),
            JValue::Int(y.saturating_add(height.max(0))),
        ],
    )
}

pub(super) const ANDROID_UNSPECIFIED: i32 = 0;
pub(super) const ANDROID_EXACTLY: i32 = 0x4000_0000;
pub(super) const ANDROID_AT_MOST: i32 = 0x8000_0000u32 as i32;

pub(super) fn android_measure_spec(size: i32, mode: i32) -> i32 {
    (size & 0x3fff_ffff) | (mode & (0xc000_0000u32 as i32))
}

pub(super) fn add_view(
    env: &mut JNIEnv,
    parent: &JObject<'_>,
    child: &JObject<'_>,
    params: Option<&JObject<'_>>,
) -> Result<(), String> {
    match params {
        Some(params) => call_void(
            env,
            parent,
            "android/view/ViewGroup",
            "addView",
            "(Landroid/view/View;Landroid/view/ViewGroup$LayoutParams;)V",
            &[JValue::Object(child), JValue::Object(params)],
        ),
        None => call_void(
            env,
            parent,
            "android/view/ViewGroup",
            "addView",
            "(Landroid/view/View;)V",
            &[JValue::Object(child)],
        ),
    }
}

pub(super) fn remove_from_parent(env: &mut JNIEnv, view: &JObject<'_>) -> Result<(), String> {
    let parent = call_obj(
        env,
        view,
        "android/view/View",
        "getParent",
        "()Landroid/view/ViewParent;",
        &[],
    )?;
    if parent.is_null() {
        return Ok(());
    }
    if class_is(env, &parent, "android/view/ViewGroup") {
        call_void(
            env,
            &parent,
            "android/view/ViewGroup",
            "removeView",
            "(Landroid/view/View;)V",
            &[JValue::Object(view)],
        )?;
    }
    Ok(())
}




pub(super) fn set_minimum_size(
    env: &mut JNIEnv,
    view: &JObject<'_>,
    min_width: i32,
    min_height: i32,
) -> Result<(), String> {
    call_void(
        env,
        view,
        "android/view/View",
        "setMinimumWidth",
        "(I)V",
        &[JValue::Int(min_width)],
    )?;
    call_void(
        env,
        view,
        "android/view/View",
        "setMinimumHeight",
        "(I)V",
        &[JValue::Int(min_height)],
    )?;
    if class_is(env, view, "android/widget/TextView") {
        let _ = call_void(
            env,
            view,
            "android/widget/TextView",
            "setMinWidth",
            "(I)V",
            &[JValue::Int(min_width)],
        );
        let _ = call_void(
            env,
            view,
            "android/widget/TextView",
            "setMinHeight",
            "(I)V",
            &[JValue::Int(min_height)],
        );
    }
    Ok(())
}

// ---- Listener factory helpers (generic Java adapters) ----------------------

pub(super) fn listener_click<'local>(
    env: &mut JNIEnv<'local>,
    host: &HostRuntime,
    id: u64,
) -> Result<JObject<'local>, String> {
    call_obj(
        env,
        host.ui.as_obj(),
        "dev/rsfusion/android/host/AndroidHost",
        "clickListener",
        "(J)Landroid/view/View$OnClickListener;",
        &[JValue::Long(id as i64)],
    )
}

pub(super) fn listener_ui_click<'local>(
    env: &mut JNIEnv<'local>,
    host: &HostRuntime,
    callback_id: u64,
    tag: i32,
) -> Result<JObject<'local>, String> {
    call_obj(
        env,
        host.ui.as_obj(),
        "dev/rsfusion/android/host/AndroidHost",
        "uiClickListener",
        "(JI)Landroid/view/View$OnClickListener;",
        &[JValue::Long(callback_id as i64), JValue::Int(tag)],
    )
}

pub(super) fn listener_ui_long_click<'local>(
    env: &mut JNIEnv<'local>,
    host: &HostRuntime,
    callback_id: u64,
) -> Result<JObject<'local>, String> {
    call_obj(
        env,
        host.ui.as_obj(),
        "dev/rsfusion/android/host/AndroidHost",
        "uiLongClickListener",
        "(J)Landroid/view/View$OnLongClickListener;",
        &[JValue::Long(callback_id as i64)],
    )
}

pub(super) fn listener_text_watcher<'local>(
    env: &mut JNIEnv<'local>,
    host: &HostRuntime,
    id: u64,
) -> Result<JObject<'local>, String> {
    call_obj(
        env,
        host.ui.as_obj(),
        "dev/rsfusion/android/host/AndroidHost",
        "textWatcher",
        "(J)Landroid/text/TextWatcher;",
        &[JValue::Long(id as i64)],
    )
}

pub(super) fn listener_html_text_watcher<'local>(
    env: &mut JNIEnv<'local>,
    host: &HostRuntime,
    id: u64,
) -> Result<JObject<'local>, String> {
    call_obj(
        env,
        host.ui.as_obj(),
        "dev/rsfusion/android/host/AndroidHost",
        "htmlTextWatcher",
        "(J)Landroid/text/TextWatcher;",
        &[JValue::Long(id as i64)],
    )
}

pub(super) fn listener_ui_text_watcher<'local>(
    env: &mut JNIEnv<'local>,
    host: &HostRuntime,
    callback_id: u64,
    tag: i32,
) -> Result<JObject<'local>, String> {
    call_obj(
        env,
        host.ui.as_obj(),
        "dev/rsfusion/android/host/AndroidHost",
        "uiTextWatcher",
        "(JI)Landroid/text/TextWatcher;",
        &[JValue::Long(callback_id as i64), JValue::Int(tag)],
    )
}

pub(super) fn listener_focus<'local>(
    env: &mut JNIEnv<'local>,
    host: &HostRuntime,
    id: u64,
) -> Result<JObject<'local>, String> {
    call_obj(
        env,
        host.ui.as_obj(),
        "dev/rsfusion/android/host/AndroidHost",
        "focusListener",
        "(J)Landroid/view/View$OnFocusChangeListener;",
        &[JValue::Long(id as i64)],
    )
}


pub(super) fn listener_checked<'local>(
    env: &mut JNIEnv<'local>,
    host: &HostRuntime,
    id: u64,
) -> Result<JObject<'local>, String> {
    call_obj(
        env,
        host.ui.as_obj(),
        "dev/rsfusion/android/host/AndroidHost",
        "checkedListener",
        "(J)Landroid/widget/CompoundButton$OnCheckedChangeListener;",
        &[JValue::Long(id as i64)],
    )
}

pub(super) fn listener_ui_checked<'local>(
    env: &mut JNIEnv<'local>,
    host: &HostRuntime,
    callback_id: u64,
) -> Result<JObject<'local>, String> {
    call_obj(
        env,
        host.ui.as_obj(),
        "dev/rsfusion/android/host/AndroidHost",
        "uiCheckedListener",
        "(J)Landroid/widget/CompoundButton$OnCheckedChangeListener;",
        &[JValue::Long(callback_id as i64)],
    )
}

pub(super) fn listener_slider<'local>(
    env: &mut JNIEnv<'local>,
    host: &HostRuntime,
    id: u64,
) -> Result<JObject<'local>, String> {
    call_obj(
        env,
        host.ui.as_obj(),
        "dev/rsfusion/android/host/AndroidHost",
        "sliderListener",
        "(J)Landroid/widget/SeekBar$OnSeekBarChangeListener;",
        &[JValue::Long(id as i64)],
    )
}

pub(super) fn listener_ui_seek<'local>(
    env: &mut JNIEnv<'local>,
    host: &HostRuntime,
    callback_id: u64,
) -> Result<JObject<'local>, String> {
    call_obj(
        env,
        host.ui.as_obj(),
        "dev/rsfusion/android/host/AndroidHost",
        "uiSeekListener",
        "(J)Landroid/widget/SeekBar$OnSeekBarChangeListener;",
        &[JValue::Long(callback_id as i64)],
    )
}

pub(super) fn listener_item_selected<'local>(
    env: &mut JNIEnv<'local>,
    host: &HostRuntime,
    id: u64,
) -> Result<JObject<'local>, String> {
    call_obj(
        env,
        host.ui.as_obj(),
        "dev/rsfusion/android/host/AndroidHost",
        "itemSelectedListener",
        "(J)Landroid/widget/AdapterView$OnItemSelectedListener;",
        &[JValue::Long(id as i64)],
    )
}

pub(super) fn listener_ui_item_selected<'local>(
    env: &mut JNIEnv<'local>,
    host: &HostRuntime,
    callback_id: u64,
) -> Result<JObject<'local>, String> {
    call_obj(
        env,
        host.ui.as_obj(),
        "dev/rsfusion/android/host/AndroidHost",
        "uiItemSelectedListener",
        "(J)Landroid/widget/AdapterView$OnItemSelectedListener;",
        &[JValue::Long(callback_id as i64)],
    )
}

pub(super) fn listener_list_click<'local>(
    env: &mut JNIEnv<'local>,
    host: &HostRuntime,
    id: u64,
) -> Result<JObject<'local>, String> {
    call_obj(
        env,
        host.ui.as_obj(),
        "dev/rsfusion/android/host/AndroidHost",
        "listItemClickListener",
        "(J)Landroid/widget/AdapterView$OnItemClickListener;",
        &[JValue::Long(id as i64)],
    )
}

pub(super) fn listener_editor_action<'local>(
    env: &mut JNIEnv<'local>,
    host: &HostRuntime,
    id: u64,
) -> Result<JObject<'local>, String> {
    call_obj(
        env,
        host.ui.as_obj(),
        "dev/rsfusion/android/host/AndroidHost",
        "editorActionListener",
        "(J)Landroid/widget/TextView$OnEditorActionListener;",
        &[JValue::Long(id as i64)],
    )
}

pub(super) fn listener_ui_editor_done<'local>(
    env: &mut JNIEnv<'local>,
    host: &HostRuntime,
    callback_id: u64,
) -> Result<JObject<'local>, String> {
    call_obj(
        env,
        host.ui.as_obj(),
        "dev/rsfusion/android/host/AndroidHost",
        "uiEditorDoneListener",
        "(J)Landroid/widget/TextView$OnEditorActionListener;",
        &[JValue::Long(callback_id as i64)],
    )
}

pub(super) fn listener_touch<'local>(
    env: &mut JNIEnv<'local>,
    host: &HostRuntime,
    id: u64,
) -> Result<JObject<'local>, String> {
    call_obj(
        env,
        host.ui.as_obj(),
        "dev/rsfusion/android/host/AndroidHost",
        "touchListener",
        "(J)Landroid/view/View$OnTouchListener;",
        &[JValue::Long(id as i64)],
    )
}

pub(super) fn listener_scroll<'local>(
    env: &mut JNIEnv<'local>,
    host: &HostRuntime,
    id: u64,
) -> Result<JObject<'local>, String> {
    call_obj(
        env,
        host.ui.as_obj(),
        "dev/rsfusion/android/host/AndroidHost",
        "scrollListener",
        "(J)Landroid/view/View$OnGenericMotionListener;",
        &[JValue::Long(id as i64)],
    )
}

pub(super) fn listener_dialog_click<'local>(
    env: &mut JNIEnv<'local>,
    host: &HostRuntime,
    callback_id: u64,
) -> Result<JObject<'local>, String> {
    call_obj(
        env,
        host.ui.as_obj(),
        "dev/rsfusion/android/host/AndroidHost",
        "dialogClickListener",
        "(J)Landroid/content/DialogInterface$OnClickListener;",
        &[JValue::Long(callback_id as i64)],
    )
}

pub(super) fn listener_dialog_cancel<'local>(
    env: &mut JNIEnv<'local>,
    host: &HostRuntime,
    callback_id: u64,
) -> Result<JObject<'local>, String> {
    call_obj(
        env,
        host.ui.as_obj(),
        "dev/rsfusion/android/host/AndroidHost",
        "dialogCancelListener",
        "(J)Landroid/content/DialogInterface$OnCancelListener;",
        &[JValue::Long(callback_id as i64)],
    )
}

pub(super) fn listener_dialog_dismiss<'local>(
    env: &mut JNIEnv<'local>,
    host: &HostRuntime,
    callback_id: u64,
) -> Result<JObject<'local>, String> {
    call_obj(
        env,
        host.ui.as_obj(),
        "dev/rsfusion/android/host/AndroidHost",
        "dialogDismissListener",
        "(J)Landroid/content/DialogInterface$OnDismissListener;",
        &[JValue::Long(callback_id as i64)],
    )
}

pub(super) fn listener_date_set<'local>(
    env: &mut JNIEnv<'local>,
    host: &HostRuntime,
    callback_id: u64,
) -> Result<JObject<'local>, String> {
    call_obj(
        env,
        host.ui.as_obj(),
        "dev/rsfusion/android/host/AndroidHost",
        "dateSetListener",
        "(J)Landroid/app/DatePickerDialog$OnDateSetListener;",
        &[JValue::Long(callback_id as i64)],
    )
}

pub(super) fn listener_time_set<'local>(
    env: &mut JNIEnv<'local>,
    host: &HostRuntime,
    callback_id: u64,
) -> Result<JObject<'local>, String> {
    call_obj(
        env,
        host.ui.as_obj(),
        "dev/rsfusion/android/host/AndroidHost",
        "timeSetListener",
        "(J)Landroid/app/TimePickerDialog$OnTimeSetListener;",
        &[JValue::Long(callback_id as i64)],
    )
}

pub(super) fn listener_global_layout<'local>(
    env: &mut JNIEnv<'local>,
    host: &HostRuntime,
    callback_id: u64,
) -> Result<JObject<'local>, String> {
    call_obj(
        env,
        host.ui.as_obj(),
        "dev/rsfusion/android/host/AndroidHost",
        "uiGlobalLayoutListener",
        "(J)Landroid/view/ViewTreeObserver$OnGlobalLayoutListener;",
        &[JValue::Long(callback_id as i64)],
    )
}

pub(super) fn listener_layout_change<'local>(
    env: &mut JNIEnv<'local>,
    host: &HostRuntime,
    callback_id: u64,
) -> Result<JObject<'local>, String> {
    call_obj(
        env,
        host.ui.as_obj(),
        "dev/rsfusion/android/host/AndroidHost",
        "uiLayoutChangeListener",
        "(J)Landroid/view/View$OnLayoutChangeListener;",
        &[JValue::Long(callback_id as i64)],
    )
}

pub(super) fn listener_window_insets<'local>(
    env: &mut JNIEnv<'local>,
    host: &HostRuntime,
    callback_id: u64,
) -> Result<JObject<'local>, String> {
    call_obj(
        env,
        host.ui.as_obj(),
        "dev/rsfusion/android/host/AndroidHost",
        "uiWindowInsetsListener",
        "(J)Landroid/view/View$OnApplyWindowInsetsListener;",
        &[JValue::Long(callback_id as i64)],
    )
}

pub(super) fn listener_runnable<'local>(
    env: &mut JNIEnv<'local>,
    host: &HostRuntime,
    callback_id: u64,
) -> Result<JObject<'local>, String> {
    call_obj(
        env,
        host.ui.as_obj(),
        "dev/rsfusion/android/host/AndroidHost",
        "uiRunnable",
        "(J)Ljava/lang/Runnable;",
        &[JValue::Long(callback_id as i64)],
    )
}

pub(super) fn listener_menu_item_click<'local>(
    env: &mut JNIEnv<'local>,
    host: &HostRuntime,
    callback_id: u64,
) -> Result<JObject<'local>, String> {
    call_obj(
        env,
        host.ui.as_obj(),
        "dev/rsfusion/android/host/AndroidHost",
        "uiPopupMenuItemClickListener",
        "(J)Landroid/widget/PopupMenu$OnMenuItemClickListener;",
        &[JValue::Long(callback_id as i64)],
    )
}

// ---- Text, paint, font helpers --------------------------------------------

pub(super) fn typeface<'local>(
    env: &mut JNIEnv<'local>,
    family: &str,
    bold: bool,
    italic: bool,
) -> Result<JObject<'local>, String> {
    theme::typeface_for(env, family, bold, italic)
}

pub(super) fn paint_with_font<'local>(
    env: &mut JNIEnv<'local>,
    host: &HostRuntime,
    family: &str,
    size_sp: f32,
    bold: bool,
    italic: bool,
    underline: bool,
) -> Result<JObject<'local>, String> {
    let paint = new_object(env, "android/graphics/Paint", "(I)V", &[JValue::Int(1)])?;
    let tf = typeface(env, family, bold, italic)?;
    call_void(
        env,
        &paint,
        "android/graphics/Paint",
        "setTypeface",
        "(Landroid/graphics/Typeface;)V",
        &[JValue::Object(&tf)],
    )?;
    call_void(
        env,
        &paint,
        "android/graphics/Paint",
        "setTextSize",
        "(F)V",
        &[JValue::Float(host.android_theme.resolved_text_size_px(size_sp))],
    )?;
    call_void(
        env,
        &paint,
        "android/graphics/Paint",
        "setUnderlineText",
        "(Z)V",
        &[JValue::Bool(bool_arg(underline))],
    )?;
    Ok(paint)
}


pub(super) fn measure_text_px(
    env: &mut JNIEnv,
    host: &HostRuntime,
    family: &str,
    size_sp: f32,
    bold: bool,
    italic: bool,
    underline: bool,
    text: &str,
) -> Result<(i32, i32), String> {
    let paint = paint_with_font(env, host, family, size_sp, bold, italic, underline)?;
    let value = jstring(env, text)?;
    let str_obj: JObject = value.into();
    let width = call_f32(
        env,
        &paint,
        "android/graphics/Paint",
        "measureText",
        "(Ljava/lang/String;)F",
        &[JValue::Object(&str_obj)],
    )?;
    let metrics = call_obj(
        env,
        &paint,
        "android/graphics/Paint",
        "getFontMetrics",
        "()Landroid/graphics/Paint$FontMetrics;",
        &[],
    )?;
    let bottom = ret_float(get_field(
        env,
        &metrics,
        "android/graphics/Paint$FontMetrics",
        "bottom",
        "F",
    )?)?;
    let top = ret_float(get_field(
        env,
        &metrics,
        "android/graphics/Paint$FontMetrics",
        "top",
        "F",
    )?)?;
    let descent = ret_float(get_field(
        env,
        &metrics,
        "android/graphics/Paint$FontMetrics",
        "descent",
        "F",
    )?)?;
    let ascent = ret_float(get_field(
        env,
        &metrics,
        "android/graphics/Paint$FontMetrics",
        "ascent",
        "F",
    )?)?;
    let mut height = (bottom - top).ceil() as i32;
    if height <= 0 {
        height = ((descent - ascent).ceil() as i32).max(1);
    }
    Ok((width.max(0.0).ceil() as i32, height.max(1)))
}

pub(super) fn font_metrics_px(
    env: &mut JNIEnv,
    host: &HostRuntime,
    family: &str,
    size_sp: f32,
    bold: bool,
    italic: bool,
    underline: bool,
) -> Result<(i32, i32, i32), String> {
    let paint = paint_with_font(env, host, family, size_sp, bold, italic, underline)?;
    let metrics = call_obj(
        env,
        &paint,
        "android/graphics/Paint",
        "getFontMetricsInt",
        "()Landroid/graphics/Paint$FontMetricsInt;",
        &[],
    )?;
    let ascent_raw = ret_int(get_field(
        env,
        &metrics,
        "android/graphics/Paint$FontMetricsInt",
        "ascent",
        "I",
    )?)?;
    let descent_raw = ret_int(get_field(
        env,
        &metrics,
        "android/graphics/Paint$FontMetricsInt",
        "descent",
        "I",
    )?)?;
    let top = ret_int(get_field(
        env,
        &metrics,
        "android/graphics/Paint$FontMetricsInt",
        "top",
        "I",
    )?)?;
    let bottom = ret_int(get_field(
        env,
        &metrics,
        "android/graphics/Paint$FontMetricsInt",
        "bottom",
        "I",
    )?)?;
    let ascent = (-ascent_raw).max(0);
    let descent = descent_raw.max(0);
    let mut height = (bottom - top).max(1);
    if height < ascent + descent {
        height = ascent + descent;
    }
    Ok((height, ascent, descent))
}

pub(super) fn measure_button_px(
    env: &mut JNIEnv,
    host: &HostRuntime,
    text: &str,
    flat: bool,
) -> Result<(i32, i32), String> {
    let button = new_view(env, "android/widget/Button", host)?;
    call_void(
        env,
        &button,
        "android/widget/Button",
        "setAllCaps",
        "(Z)V",
        &[JValue::Bool(0)],
    )?;
    set_text(env, &button, text)?;
    if flat {
        set_background_drawable(env, &button, None)?;
    }
    call_void(
        env,
        &button,
        "android/view/View",
        "measure",
        "(II)V",
        &[JValue::Int(0), JValue::Int(0)],
    )?;
    let width = call_i32(
        env,
        &button,
        "android/view/View",
        "getMeasuredWidth",
        "()I",
        &[],
    )?;
    let height = call_i32(
        env,
        &button,
        "android/view/View",
        "getMeasuredHeight",
        "()I",
        &[],
    )?;
    Ok((width, height))
}

// ---- Platform services -----------------------------------------------------

pub(super) fn open_url(env: &mut JNIEnv, host: &HostRuntime, url: &str) {
    let result = (|| -> Result<(), String> {
        let url_obj = jstring(env, url)?;
        let url_jobj: JObject = url_obj.into();
        let uri = call_static_method(
            env,
            "android/net/Uri",
            "parse",
            "(Ljava/lang/String;)Landroid/net/Uri;",
            &[JValue::Object(&url_jobj)],
        )?;
        let uri_obj = ret_object(uri)?;
        let action = jstring(env, "android.intent.action.VIEW")?;
        let action_obj: JObject = action.into();
        let intent = new_object(
            env,
            "android/content/Intent",
            "(Ljava/lang/String;Landroid/net/Uri;)V",
            &[JValue::Object(&action_obj), JValue::Object(&uri_obj)],
        )?;
        call_void(
            env,
            host.activity.as_obj(),
            "android/app/Activity",
            "startActivity",
            "(Landroid/content/Intent;)V",
            &[JValue::Object(&intent)],
        )
    })();
    if let Err(err) = result {
        super::support::log_warn(&format!("openUrl failed: {err}"));
    }
}

pub(super) fn set_clipboard_text(env: &mut JNIEnv, host: &HostRuntime, text: &str) {
    let result = (|| -> Result<(), String> {
        let service = jstring(env, "clipboard")?;
        let service_obj: JObject = service.into();
        let manager = call_obj(
            env,
            host.activity.as_obj(),
            "android/content/Context",
            "getSystemService",
            "(Ljava/lang/String;)Ljava/lang/Object;",
            &[JValue::Object(&service_obj)],
        )?;
        if manager.is_null() {
            return Ok(());
        }
        let label = jstring(env, "rsfusion")?;
        let label_obj: JObject = label.into();
        let text_value = jstring(env, text)?;
        let text_obj: JObject = text_value.into();
        let clip = call_static_method(
            env,
            "android/content/ClipData",
            "newPlainText",
            "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Landroid/content/ClipData;",
            &[JValue::Object(&label_obj), JValue::Object(&text_obj)],
        )?;
        let clip_obj = ret_object(clip)?;
        call_void(
            env,
            &manager,
            "android/content/ClipboardManager",
            "setPrimaryClip",
            "(Landroid/content/ClipData;)V",
            &[JValue::Object(&clip_obj)],
        )
    })();
    if let Err(err) = result {
        super::support::log_warn(&format!("setClipboardText failed: {err}"));
    }
}

pub(super) fn get_clipboard_text(env: &mut JNIEnv, host: &HostRuntime) -> Option<String> {
    let service = jstring(env, "clipboard").ok()?;
    let service_obj: JObject = service.into();
    let manager = call_obj(
        env,
        host.activity.as_obj(),
        "android/content/Context",
        "getSystemService",
        "(Ljava/lang/String;)Ljava/lang/Object;",
        &[JValue::Object(&service_obj)],
    )
    .ok()?;
    if manager.is_null() {
        return None;
    }
    let has = call_bool(
        env,
        &manager,
        "android/content/ClipboardManager",
        "hasPrimaryClip",
        "()Z",
        &[],
    )
    .ok()?;
    if !has {
        return None;
    }
    let clip = call_obj(
        env,
        &manager,
        "android/content/ClipboardManager",
        "getPrimaryClip",
        "()Landroid/content/ClipData;",
        &[],
    )
    .ok()?;
    if clip.is_null() {
        return None;
    }
    let count = call_i32(
        env,
        &clip,
        "android/content/ClipData",
        "getItemCount",
        "()I",
        &[],
    )
    .ok()?;
    if count <= 0 {
        return None;
    }
    let item = call_obj(
        env,
        &clip,
        "android/content/ClipData",
        "getItemAt",
        "(I)Landroid/content/ClipData$Item;",
        &[JValue::Int(0)],
    )
    .ok()?;
    let text = call_obj(
        env,
        &item,
        "android/content/ClipData$Item",
        "coerceToText",
        "(Landroid/content/Context;)Ljava/lang/CharSequence;",
        &[JValue::Object(host.activity.as_obj())],
    )
    .ok()?;
    to_string(env, &text)
}

pub(super) fn hide_soft_keyboard(env: &mut JNIEnv, host: &HostRuntime, view: &JObject<'_>) {
    let result = (|| -> Result<(), String> {
        let service = jstring(env, "input_method")?;
        let service_obj: JObject = service.into();
        let imm = call_obj(
            env,
            host.activity.as_obj(),
            "android/content/Context",
            "getSystemService",
            "(Ljava/lang/String;)Ljava/lang/Object;",
            &[JValue::Object(&service_obj)],
        )?;
        if imm.is_null() {
            return Ok(());
        }
        let token = call_obj(
            env,
            view,
            "android/view/View",
            "getWindowToken",
            "()Landroid/os/IBinder;",
            &[],
        )?;
        call_ignore(
            env,
            &imm,
            "android/view/inputmethod/InputMethodManager",
            "hideSoftInputFromWindow",
            "(Landroid/os/IBinder;I)Z",
            &[JValue::Object(&token), JValue::Int(0)],
        )
    })();
    if let Err(err) = result {
        super::support::log_warn(&format!("hideSoftKeyboard failed: {err}"));
    }
}

pub(super) fn show_soft_keyboard(env: &mut JNIEnv, host: &HostRuntime, view: &JObject<'_>) {
    let result = (|| -> Result<(), String> {
        let service = jstring(env, "input_method")?;
        let service_obj: JObject = service.into();
        let imm = call_obj(
            env,
            host.activity.as_obj(),
            "android/content/Context",
            "getSystemService",
            "(Ljava/lang/String;)Ljava/lang/Object;",
            &[JValue::Object(&service_obj)],
        )?;
        if imm.is_null() {
            return Ok(());
        }
        call_ignore(
            env,
            &imm,
            "android/view/inputmethod/InputMethodManager",
            "showSoftInput",
            "(Landroid/view/View;I)Z",
            &[JValue::Object(view), JValue::Int(1)],
        )
    })();
    if let Err(err) = result {
        super::support::log_warn(&format!("showSoftKeyboard failed: {err}"));
    }
}

// ---- Colors / drawables / bitmaps -----------------------------------------

pub(super) fn argb_rgb(r: u8, g: u8, b: u8) -> i32 {
    (0xFF00_0000u32 | ((r as u32) << 16) | ((g as u32) << 8) | b as u32) as i32
}

pub(super) fn color_from_rgb(r: i32, g: i32, b: i32) -> i32 {
    let clamp = |v: i32| v.max(0).min(255) as u32;
    (0xFF00_0000u32 | (clamp(r) << 16) | (clamp(g) << 8) | clamp(b)) as i32
}


pub(super) fn color_red(color: i32) -> i32 {
    (((color as u32) >> 16) & 0xff) as i32
}

pub(super) fn color_green(color: i32) -> i32 {
    (((color as u32) >> 8) & 0xff) as i32
}

pub(super) fn color_blue(color: i32) -> i32 {
    ((color as u32) & 0xff) as i32
}

pub(super) fn blend_color(background: i32, foreground: i32, t: f32) -> i32 {
    let t = t.max(0.0).min(1.0);
    let r = (color_red(background) as f32 * (1.0 - t) + color_red(foreground) as f32 * t).round()
        as i32;
    let g = (color_green(background) as f32 * (1.0 - t) + color_green(foreground) as f32 * t)
        .round() as i32;
    let b = (color_blue(background) as f32 * (1.0 - t) + color_blue(foreground) as f32 * t).round()
        as i32;
    color_from_rgb(r, g, b)
}


pub(super) fn clone_drawable_with_resources<'local>(
    env: &mut JNIEnv<'local>,
    drawable: &JObject<'_>,
    resources: &JObject<'_>,
) -> Result<Option<JObject<'local>>, String> {
    if drawable.is_null() {
        return Ok(None);
    }
    let state = call_obj(
        env,
        drawable,
        "android/graphics/drawable/Drawable",
        "getConstantState",
        "()Landroid/graphics/drawable/Drawable$ConstantState;",
        &[],
    )?;
    if state.is_null() {
        return Ok(Some(env.new_local_ref(drawable).map_err(|e| format!("new_local_ref: {e}"))?));
    }
    let new_drawable = call_obj(
        env,
        &state,
        "android/graphics/drawable/Drawable$ConstantState",
        "newDrawable",
        "(Landroid/content/res/Resources;)Landroid/graphics/drawable/Drawable;",
        &[JValue::Object(resources)],
    )?;
    if new_drawable.is_null() {
        return Ok(None);
    }
    let _ = call_obj(
        env,
        &new_drawable,
        "android/graphics/drawable/Drawable",
        "mutate",
        "()Landroid/graphics/drawable/Drawable;",
        &[],
    );
    Ok(Some(new_drawable))
}

pub(super) fn decode_bitmap<'local>(
    env: &mut JNIEnv<'local>,
    bytes: &[u8],
) -> Result<Option<JObject<'local>>, String> {
    if bytes.is_empty() {
        return Ok(None);
    }
    let array = byte_array(env, bytes)?;
    let bitmap = call_static_method(
        env,
        "android/graphics/BitmapFactory",
        "decodeByteArray",
        "([BII)Landroid/graphics/Bitmap;",
        &[JValue::Object(&array), JValue::Int(0), JValue::Int(bytes.len() as i32)],
    )?;
    let bitmap = ret_object(bitmap)?;
    if bitmap.is_null() {
        Ok(None)
    } else {
        Ok(Some(bitmap))
    }
}

pub(super) fn scale_bitmap<'local>(
    env: &mut JNIEnv<'local>,
    bitmap: &JObject<'_>,
    width: i32,
    height: i32,
) -> Result<JObject<'local>, String> {
    ret_object(call_static_method(
        env,
        "android/graphics/Bitmap",
        "createScaledBitmap",
        "(Landroid/graphics/Bitmap;IIZ)Landroid/graphics/Bitmap;",
        &[
            JValue::Object(bitmap),
            JValue::Int(width),
            JValue::Int(height),
            JValue::Bool(1),
        ],
    )?)
}

pub(super) fn bitmap_size(env: &mut JNIEnv, bitmap: &JObject<'_>) -> (i32, i32) {
    let w = call_i32(env, bitmap, "android/graphics/Bitmap", "getWidth", "()I", &[])
        .unwrap_or(0);
    let h = call_i32(env, bitmap, "android/graphics/Bitmap", "getHeight", "()I", &[])
        .unwrap_or(0);
    (w, h)
}

pub(super) fn recycle_bitmap(env: &mut JNIEnv, bitmap: &JObject<'_>) {
    if bitmap.is_null() {
        return;
    }
    let recycled = call_bool(env, bitmap, "android/graphics/Bitmap", "isRecycled", "()Z", &[])
        .unwrap_or(true);
    if !recycled {
        let _ = call_void(env, bitmap, "android/graphics/Bitmap", "recycle", "()V", &[]);
    }
}


