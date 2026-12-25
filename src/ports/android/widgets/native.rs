//! Native Android framework widget creation, property application and internal
//! event handling implemented in Rust via cached JNI framework calls.

use super::super::android_api as api;
use super::super::bridge::{self, HostRuntime, NativeEvent};
use super::super::jni_support::*;
use super::super::runtime::RichEditState;
use super::super::support;
use super::super::AndroidBackend;
use super::state::State;
use crate::tree::EltId;
use crate::types::{Color, PropKind, PropValue, SelRange};
use jni::objects::{GlobalRef, JObject, JValue};
use jni::JNIEnv;

const GRAVITY_START: i32 = 0x0080_0003;
const GRAVITY_END: i32 = 0x0080_0005;

pub(super) const KIND_CONTAINER: i32 = 2;
pub(super) const KIND_BUTTON: i32 = 3;
pub(super) const KIND_TEXT: i32 = 4;
pub(super) const KIND_TEXT_FIELD: i32 = 5;
pub(super) const KIND_TEXT_AREA: i32 = 6;
pub(super) const KIND_COMBO_BOX: i32 = 8;
pub(super) const KIND_CHECK_BOX: i32 = 9;
pub(super) const KIND_PROGRESS_BAR: i32 = 10;
pub(super) const KIND_IMAGE: i32 = 12;
pub(super) const KIND_SLIDER: i32 = 13;
pub(super) const KIND_RADIO_BUTTON: i32 = 14;
pub(super) const KIND_SPIN_BOX: i32 = 15;
pub(super) const KIND_HYPERLINK: i32 = 16;
pub(super) const KIND_DATE_PICKER: i32 = 17;
pub(super) const KIND_LIST_BOX: i32 = 18;
pub(super) const KIND_H_LINE: i32 = 20;
pub(super) const KIND_V_LINE: i32 = 21;
pub(super) const KIND_SPACER: i32 = 22;
pub(super) const KIND_RICH_TEXT_AREA: i32 = 26;
pub(super) const KIND_DOUBLE_SPIN_BOX: i32 = 27;
pub(super) const KIND_TIME_PICKER: i32 = 29;

fn dp(density: f32, value: f32) -> i32 {
    (value * density).round() as i32
}


fn match_parent() -> i32 {
    -1
}

fn gravity_name_value(env: &mut JNIEnv, value: &str) -> i32 {
    match value {
        "CENTER_HORIZONTAL" => api::gravity(env, "CENTER_HORIZONTAL"),
        "END" => GRAVITY_END,
        "CENTER" => api::gravity(env, "CENTER"),
        "TOP" => api::gravity(env, "TOP"),
        "CENTER_VERTICAL" => api::gravity(env, "CENTER_VERTICAL"),
        _ => api::gravity(env, "START"),
    }
}

fn linear_params<'local>(
    env: &mut JNIEnv<'local>,
    width: i32,
    height: i32,
    weight: f32,
) -> Result<JObject<'local>, String> {
    if weight > 0.0 {
        new_object(
            env,
            "android/widget/LinearLayout$LayoutParams",
            "(IIF)V",
            &[JValue::Int(width), JValue::Int(height), JValue::Float(weight)],
        )
    } else {
        new_object(
            env,
            "android/widget/LinearLayout$LayoutParams",
            "(II)V",
            &[JValue::Int(width), JValue::Int(height)],
        )
    }
}

fn frame_params<'local>(
    env: &mut JNIEnv<'local>,
    width: i32,
    height: i32,
    gravity_value: i32,
) -> Result<JObject<'local>, String> {
    new_object(
        env,
        "android/widget/FrameLayout$LayoutParams",
        "(III)V",
        &[
            JValue::Int(width),
            JValue::Int(height),
            JValue::Int(gravity_value),
        ],
    )
}

fn set_on_click(env: &mut JNIEnv, view: &JObject<'_>, listener: &JObject<'_>) -> Result<(), String> {
    api::call_void(
        env,
        view,
        "android/view/View",
        "setOnClickListener",
        "(Landroid/view/View$OnClickListener;)V",
        &[JValue::Object(listener)],
    )
}

fn set_on_focus(env: &mut JNIEnv, view: &JObject<'_>, listener: &JObject<'_>) -> Result<(), String> {
    api::call_void(
        env,
        view,
        "android/view/View",
        "setOnFocusChangeListener",
        "(Landroid/view/View$OnFocusChangeListener;)V",
        &[JValue::Object(listener)],
    )
}

fn set_text_watcher(
    env: &mut JNIEnv,
    view: &JObject<'_>,
    watcher: &JObject<'_>,
) -> Result<(), String> {
    api::call_void(
        env,
        view,
        "android/widget/TextView",
        "addTextChangedListener",
        "(Landroid/text/TextWatcher;)V",
        &[JValue::Object(watcher)],
    )
}

fn empty_charseq<'local>(env: &mut JNIEnv<'local>) -> Result<JObject<'local>, String> {
    let value = jstring(env, "")?;
    Ok(value.into())
}

fn get_resources<'local>(
    env: &mut JNIEnv<'local>,
    host: &HostRuntime,
) -> Result<JObject<'local>, String> {
    api::call_obj(
        env,
        host.activity.as_obj(),
        "android/content/ContextWrapper",
        "getResources",
        "()Landroid/content/res/Resources;",
        &[],
    )
}

fn clone_default_bg(
    env: &mut JNIEnv,
    host: &HostRuntime,
    view: &JObject<'_>,
) -> Option<GlobalRef> {
    let drawable = api::call_obj(
        env,
        view,
        "android/view/View",
        "getBackground",
        "()Landroid/graphics/drawable/Drawable;",
        &[],
    )
    .ok()?;
    if drawable.is_null() {
        return None;
    }
    let resources = get_resources(env, host).ok()?;
    let cloned = api::clone_drawable_with_resources(env, &drawable, &resources)
        .ok()
        .flatten()?;
    env.new_global_ref(&cloned).ok()
}

fn text_view_current_color(env: &mut JNIEnv, view: &JObject<'_>, fallback: i32) -> i32 {
    api::call_i32(
        env,
        view,
        "android/widget/TextView",
        "getCurrentTextColor",
        "()I",
        &[],
    )
    .unwrap_or(fallback)
}

fn setup_edit_text(
    env: &mut JNIEnv,
    host: &HostRuntime,
    view: &JObject<'_>,
    multiline: bool,
) -> Result<(), String> {
    let start = GRAVITY_START;
    if multiline {
        api::call_void(env, view, "android/widget/TextView", "setSingleLine", "(Z)V", &[JValue::Bool(0)])?;
        api::call_void(
            env,
            view,
            "android/widget/TextView",
            "setInputType",
            "(I)V",
            &[JValue::Int(0x1 | 0x20000 | 0x80000)],
        )?;
        let top = api::gravity(env, "TOP");
        api::set_gravity(env, view, "android/widget/TextView", top | start)?;
        api::call_void(
            env,
            view,
            "android/widget/TextView",
            "setHorizontallyScrolling",
            "(Z)V",
            &[JValue::Bool(0)],
        )?;
        api::call_void(
            env,
            view,
            "android/view/View",
            "setVerticalScrollBarEnabled",
            "(Z)V",
            &[JValue::Bool(1)],
        )?;
        api::call_void(env, view, "android/widget/TextView", "setMinLines", "(I)V", &[JValue::Int(2)])?;
    } else {
        api::call_void(env, view, "android/widget/TextView", "setSingleLine", "(Z)V", &[JValue::Bool(1)])?;
        api::call_void(
            env,
            view,
            "android/widget/TextView",
            "setInputType",
            "(I)V",
            &[JValue::Int(0x1 | 0x80000)],
        )?;
        api::call_void(env, view, "android/widget/TextView", "setImeOptions", "(I)V", &[JValue::Int(6)])?;
        let center_v = api::gravity(env, "CENTER_VERTICAL");
        api::set_gravity(env, view, "android/widget/TextView", center_v | start)?;
        api::call_void(
            env,
            view,
            "android/widget/TextView",
            "setSelectAllOnFocus",
            "(Z)V",
            &[JValue::Bool(0)],
        )?;
    }
    let empty = empty_charseq(env)?;
    api::call_void(
        env,
        view,
        "android/widget/TextView",
        "setHint",
        "(Ljava/lang/CharSequence;)V",
        &[JValue::Object(&empty)],
    )?;
    api::set_text(env, view, "")?;
    let _ = host;
    Ok(())
}

fn compact_button<'local>(
    env: &mut JNIEnv<'local>,
    host: &HostRuntime,
    label: &str,
) -> Result<JObject<'local>, String> {
    let button = api::new_view(env, "android/widget/Button", host)?;
    api::set_text(env, &button, label)?;
    api::call_void(env, &button, "android/widget/Button", "setAllCaps", "(Z)V", &[JValue::Bool(0)])?;
    let center = api::gravity(env, "CENTER");
    api::set_gravity(env, &button, "android/widget/TextView", center)?;
    api::call_void(
        env,
        &button,
        "android/widget/TextView",
        "setTextSize",
        "(IF)V",
        &[JValue::Int(2), JValue::Float(14.0)],
    )?;
    api::set_padding(env, &button, 0, 0, 0, 0)?;
    api::call_void(env, &button, "android/widget/TextView", "setMinWidth", "(I)V", &[JValue::Int(0)])?;
    api::call_void(env, &button, "android/widget/TextView", "setMinimumWidth", "(I)V", &[JValue::Int(0)])?;
    api::call_void(env, &button, "android/widget/TextView", "setMinHeight", "(I)V", &[JValue::Int(0)])?;
    api::call_void(env, &button, "android/widget/TextView", "setMinimumHeight", "(I)V", &[JValue::Int(0)])?;
    api::call_void(env, &button, "android/widget/TextView", "setIncludeFontPadding", "(Z)V", &[JValue::Bool(0)])?;
    api::call_void(env, &button, "android/view/View", "setFocusable", "(Z)V", &[JValue::Bool(0)])?;
    api::call_void(env, &button, "android/view/View", "setFocusableInTouchMode", "(Z)V", &[JValue::Bool(0)])?;
    Ok(button)
}

fn combo_box_background<'local>(
    env: &mut JNIEnv<'local>,
    host: &HostRuntime,
    fill_color: i32,
) -> Result<JObject<'local>, String> {
    let bg_box = new_object(env, "android/graphics/drawable/GradientDrawable", "()V", &[])?;
    api::call_void(env, &bg_box, "android/graphics/drawable/GradientDrawable", "setShape", "(I)V", &[JValue::Int(0)])?;
    api::call_void(
        env,
        &bg_box,
        "android/graphics/drawable/GradientDrawable",
        "setCornerRadius",
        "(F)V",
        &[JValue::Float(dp(host.density, 4.0) as f32)],
    )?;
    api::call_void(env, &bg_box, "android/graphics/drawable/GradientDrawable", "setColor", "(I)V", &[JValue::Int(fill_color)])?;
    api::call_void(
        env,
        &bg_box,
        "android/graphics/drawable/GradientDrawable",
        "setStroke",
        "(II)V",
        &[JValue::Int(dp(host.density, 1.0).max(1)), JValue::Int(host.android_theme.border)],
    )?;
    let arrow_id = get_static_field(env, "android/R$drawable", "arrow_down_float", "I")
        .and_then(ret_int)
        .unwrap_or(0);
    let arrow = if arrow_id != 0 {
        match api::call_obj(
            env,
            host.activity.as_obj(),
            "android/content/Context",
            "getDrawable",
            "(I)Landroid/graphics/drawable/Drawable;",
            &[JValue::Int(arrow_id)],
        ) {
            Ok(drawable) if !drawable.is_null() => {
                let _ = api::call_obj(
                    env,
                    &drawable,
                    "android/graphics/drawable/Drawable",
                    "mutate",
                    "()Landroid/graphics/drawable/Drawable;",
                    &[],
                );
                let _ = api::call_void(
                    env,
                    &drawable,
                    "android/graphics/drawable/Drawable",
                    "setTint",
                    "(I)V",
                    &[JValue::Int(host.android_theme.foreground)],
                );
                Some(drawable)
            }
            _ => None,
        }
    } else {
        None
    };
    if let Some(arrow) = arrow {
        let edges = object_array(env, "android/graphics/drawable/Drawable", &[bg_box, arrow])?;
        let layers = new_object(
            env,
            "android/graphics/drawable/LayerDrawable",
            "([Landroid/graphics/drawable/Drawable;)V",
            &[JValue::Object(&edges)],
        )?;
        let layer_width = dp(host.density, 12.0).max(1);
        api::call_void(
            env,
            &layers,
            "android/graphics/drawable/LayerDrawable",
            "setLayerWidth",
            "(II)V",
            &[JValue::Int(1), JValue::Int(layer_width)],
        )?;
        api::call_void(
            env,
            &layers,
            "android/graphics/drawable/LayerDrawable",
            "setLayerHeight",
            "(II)V",
            &[JValue::Int(1), JValue::Int(layer_width)],
        )?;
        let center_v = api::gravity(env, "CENTER_VERTICAL");
        api::call_void(
            env,
            &layers,
            "android/graphics/drawable/LayerDrawable",
            "setLayerGravity",
            "(II)V",
            &[JValue::Int(1), JValue::Int(GRAVITY_END | center_v)],
        )?;
        api::call_void(
            env,
            &layers,
            "android/graphics/drawable/LayerDrawable",
            "setLayerInsetRight",
            "(II)V",
            &[JValue::Int(1), JValue::Int(dp(host.density, 12.0))],
        )?;
        return Ok(layers);
    }
    Ok(bg_box)
}

fn set_compound_icon(
    env: &mut JNIEnv,
    host: &HostRuntime,
    view: &JObject<'_>,
    bytes: &[u8],
    icon_size_dp: i32,
    kind: i32,
) -> Result<(), String> {
    let mut drawable: Option<JObject> = None;
    if !bytes.is_empty() {
        if let Some(bitmap) = api::decode_bitmap(env, bytes)? {
            let size_dp = if icon_size_dp > 0 {
                icon_size_dp
            } else if kind == KIND_BUTTON {
                18
            } else {
                20
            };
            let size_px = dp(host.density, size_dp as f32).max(1);
            let resources = get_resources(env, host)?;
            let bd = new_object(
                env,
                "android/graphics/drawable/BitmapDrawable",
                "(Landroid/content/res/Resources;Landroid/graphics/Bitmap;)V",
                &[JValue::Object(&resources), JValue::Object(&bitmap)],
            )?;
            api::call_void(
                env,
                &bd,
                "android/graphics/drawable/Drawable",
                "setBounds",
                "(IIII)V",
                &[JValue::Int(0), JValue::Int(0), JValue::Int(size_px), JValue::Int(size_px)],
            )?;
            api::call_void(
                env,
                view,
                "android/widget/TextView",
                "setCompoundDrawablePadding",
                "(I)V",
                &[JValue::Int(dp(host.density, 4.0))],
            )?;
            drawable = Some(bd);
        }
    }
    let null = JObject::null();
    match drawable {
        Some(d) => api::call_void(
            env,
            view,
            "android/widget/TextView",
            "setCompoundDrawablesRelative",
            "(Landroid/graphics/drawable/Drawable;Landroid/graphics/drawable/Drawable;Landroid/graphics/drawable/Drawable;Landroid/graphics/drawable/Drawable;)V",
            &[JValue::Object(&d), JValue::Object(&null), JValue::Object(&null), JValue::Object(&null)],
        ),
        None => api::call_void(
            env,
            view,
            "android/widget/TextView",
            "setCompoundDrawablesRelative",
            "(Landroid/graphics/drawable/Drawable;Landroid/graphics/drawable/Drawable;Landroid/graphics/drawable/Drawable;Landroid/graphics/drawable/Drawable;)V",
            &[JValue::Object(&null), JValue::Object(&null), JValue::Object(&null), JValue::Object(&null)],
        ),
    }
}

fn utf16_offset(text: &str, char_index: usize) -> usize {
    let total = text.encode_utf16().count();
    text.chars()
        .take(char_index)
        .map(|ch| ch.len_utf16())
        .sum::<usize>()
        .min(total)
}

fn apply_selection_values(
    env: &mut JNIEnv,
    view: &JObject<'_>,
    sel_mode: i32,
    sel_start: i32,
    sel_end: i32,
) {
    let text = api::get_text(env, view);
    let total = text.encode_utf16().count();
    let (start, end) = match sel_mode {
        1 => (0, total),
        2 => {
            let a = utf16_offset(&text, sel_start.max(0) as usize);
            let b = utf16_offset(&text, sel_end.max(0) as usize);
            if b > a {
                (a, b)
            } else {
                (a, a)
            }
        }
        _ => (0, 0),
    };
    if start == end {
        let _ = api::call_void(
            env,
            view,
            "android/widget/EditText",
            "setSelection",
            "(I)V",
            &[JValue::Int(start as i32)],
        );
    } else {
        let _ = api::call_void(
            env,
            view,
            "android/widget/EditText",
            "setSelection",
            "(II)V",
            &[JValue::Int(start as i32), JValue::Int(end as i32)],
        );
    }
}

fn set_edit_text_and_selection(
    env: &mut JNIEnv,
    view: &JObject<'_>,
    text: &str,
    state: &State,
) {
    let current = api::get_text(env, view);
    if current == text {
        return;
    }
    let _ = api::set_text(env, view, text);
    if state.sel_set {
        apply_selection_values(env, view, state.sel_mode, state.sel_start, state.sel_end);
    }
}

fn apply_password_values(env: &mut JNIEnv, host: &HostRuntime, view: &JObject<'_>, state: &State, kind: i32) {
    let mut input_type = 0x1 | 0x80000;
    if state.password {
        input_type |= 0x80;
    }
    let _ = api::call_void(env, view, "android/widget/TextView", "setInputType", "(I)V", &[JValue::Int(input_type)]);
    if kind == KIND_TEXT_FIELD {
        let _ = api::call_void(env, view, "android/widget/TextView", "setSingleLine", "(Z)V", &[JValue::Bool(1)]);
    }
    if state.password {
        if let Ok(value) = call_static_method(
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
                view,
                "android/widget/TextView",
                "setTransformationMethod",
                "(Landroid/text/method/TransformationMethod;)V",
                &[JValue::Object(&value)],
            );
        }
    } else {
        let _ = api::call_void(
            env,
            view,
            "android/widget/TextView",
            "setTransformationMethod",
            "(Landroid/text/method/TransformationMethod;)V",
            &[JValue::Object(&JObject::null())],
        );
    }
    if kind == KIND_TEXT_FIELD {
        let _ = set_compound_icon(env, host, view, &state.icon_bytes, state.icon_size_dp, kind);
    }
    if state.sel_set {
        apply_selection_values(env, view, state.sel_mode, state.sel_start, state.sel_end);
    }
}

fn format_double(value: f64, decimals: i32) -> String {
    let safe = decimals.clamp(0, 20) as usize;
    format!("{:.*}", safe, value)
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

fn parse_int_text(text: &str) -> Option<i64> {
    let cleaned = text.trim().replace(',', "").replace('\u{a0}', "");
    cleaned.parse::<i64>().ok()
}

fn format_date(year: i32, month: i32, day: i32) -> String {
    format!("{year:04}-{month:02}-{day:02}")
}

fn format_time(hour: i32, minute: i32, second: i32) -> String {
    format!("{hour:02}:{minute:02}:{second:02}")
}

pub(in crate::ports::android) fn parse_date_text(text: &str) -> Option<(i32, i32, i32)> {
    let parts: Vec<&str> = text.trim().split('-').collect();
    if parts.len() != 3 {
        return None;
    }
    let year = parts[0].trim().parse::<i32>().ok()?;
    let month = parts[1].trim().parse::<i32>().ok()?;
    let day = parts[2].trim().parse::<i32>().ok()?;
    if !(1..=9999).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let max_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => 0,
    };
    if day > max_day {
        return None;
    }
    Some((year, month, day))
}

pub(in crate::ports::android) fn parse_time_text(text: &str) -> Option<(i32, i32, i32)> {
    let parts: Vec<&str> = text.trim().split(':').collect();
    if parts.len() < 2 || parts.len() > 3 {
        return None;
    }
    let hour = parts[0].trim().parse::<i32>().ok()?;
    let minute = parts[1].trim().parse::<i32>().ok()?;
    let second = if parts.len() == 3 {
        parts[2].trim().parse::<i32>().ok()?
    } else {
        0
    };
    if !(0..24).contains(&hour) || !(0..60).contains(&minute) || !(0..60).contains(&second) {
        return None;
    }
    Some((hour, minute, second))
}

fn current_date_values(env: &mut JNIEnv) -> (i32, i32, i32) {
    let cal = match new_object(env, "java/util/GregorianCalendar", "()V", &[]) {
        Ok(cal) => cal,
        Err(_) => return (1970, 1, 1),
    };
    let get = |env: &mut JNIEnv, field: i32| -> i32 {
        api::call_i32(env, &cal, "java/util/Calendar", "get", "(I)I", &[JValue::Int(field)])
            .unwrap_or(0)
    };
    let year = get(env, 1);
    let month = get(env, 2) + 1;
    let day = get(env, 5);
    (year, month, day)
}

fn current_time_values(env: &mut JNIEnv) -> (i32, i32, i32) {
    let cal = match new_object(env, "java/util/GregorianCalendar", "()V", &[]) {
        Ok(cal) => cal,
        Err(_) => return (0, 0, 0),
    };
    let get = |env: &mut JNIEnv, field: i32| -> i32 {
        api::call_i32(env, &cal, "java/util/Calendar", "get", "(I)I", &[JValue::Int(field)])
            .unwrap_or(0)
    };
    (get(env, 11), get(env, 12), get(env, 13))
}

fn setup_spin_field(
    env: &mut JNIEnv,
    host: &HostRuntime,
    field: &JObject<'_>,
    handle: u64,
    is_double: bool,
) -> Result<(), String> {
    api::call_void(env, field, "android/widget/TextView", "setSingleLine", "(Z)V", &[JValue::Bool(1)])?;
    let end = GRAVITY_END;
    let center_v = api::gravity(env, "CENTER_VERTICAL");
    api::set_gravity(env, field, "android/widget/TextView", end | center_v)?;
    api::call_void(env, field, "android/widget/TextView", "setImeOptions", "(I)V", &[JValue::Int(6)])?;
    let p = dp(host.density, 8.0);
    let pv = dp(host.density, 4.0);
    api::set_padding(env, field, p, pv, p, pv)?;
    let input_type = if is_double {
        0x2 | 0x2000 | 0x1000
    } else {
        0x2 | 0x1000
    };
    api::call_void(env, field, "android/widget/TextView", "setInputType", "(I)V", &[JValue::Int(input_type)])?;
    let focus = api::listener_focus(env, host, handle)?;
    set_on_focus(env, field, &focus)?;
    let editor = api::listener_editor_action(env, host, handle)?;
    api::call_void(
        env,
        field,
        "android/widget/TextView",
        "setOnEditorActionListener",
        "(Landroid/widget/TextView$OnEditorActionListener;)V",
        &[JValue::Object(&editor)],
    )?;
    Ok(())
}

fn apply_list_selection_values(env: &mut JNIEnv, list: &GlobalRef, options_len: usize, selection: &[usize]) {
    let _ = api::call_void(env, list, "android/widget/ListView", "clearChoices", "()V", &[]);
    let mut first = -1i32;
    for &index in selection {
        if index < options_len {
            let _ = api::call_void(
                env,
                list,
                "android/widget/ListView",
                "setItemChecked",
                "(IZ)V",
                &[JValue::Int(index as i32), JValue::Bool(1)],
            );
            if first < 0 {
                first = index as i32;
            }
        }
    }
    if first >= 0 {
        let _ = api::call_void(
            env,
            list,
            "android/widget/ListView",
            "setSelection",
            "(I)V",
            &[JValue::Int(first)],
        );
    }
}

fn apply_list_options_values(
    env: &mut JNIEnv,
    adapter: &GlobalRef,
    list: Option<&GlobalRef>,
    options: &[String],
    selection: &[usize],
) {
    let _ = api::call_void(env, adapter, "android/widget/ArrayAdapter", "clear", "()V", &[]);
    for option in options {
        local_frame(env, |env| {
            if let Ok(value) = jstring(env, option) {
                let obj: JObject = value.into();
                let _ = api::call_void(
                    env,
                    adapter,
                    "android/widget/ArrayAdapter",
                    "add",
                    "(Ljava/lang/Object;)V",
                    &[JValue::Object(&obj)],
                );
            }
        });
    }
    let _ = api::call_void(
        env,
        adapter,
        "android/widget/ArrayAdapter",
        "notifyDataSetChanged",
        "()V",
        &[],
    );
    if let Some(list) = list {
        apply_list_selection_values(env, list, options.len(), selection);
    }
}

fn populate_combo_values(
    env: &mut JNIEnv,
    adapter: &GlobalRef,
    spinner: Option<&GlobalRef>,
    options: &[String],
    chosen: i32,
) {
    let _ = api::call_void(env, adapter, "android/widget/ArrayAdapter", "clear", "()V", &[]);
    for option in options {
        local_frame(env, |env| {
            if let Ok(value) = jstring(env, option) {
                let obj: JObject = value.into();
                let _ = api::call_void(
                    env,
                    adapter,
                    "android/widget/ArrayAdapter",
                    "add",
                    "(Ljava/lang/Object;)V",
                    &[JValue::Object(&obj)],
                );
            }
        });
    }
    let _ = api::call_void(
        env,
        adapter,
        "android/widget/ArrayAdapter",
        "notifyDataSetChanged",
        "()V",
        &[],
    );
    if chosen >= 0 {
        if let Some(spinner) = spinner {
            let _ = api::call_void(
                env,
                spinner,
                "android/widget/AdapterView",
                "setSelection",
                "(I)V",
                &[JValue::Int(chosen)],
            );
        }
    }
}

fn apply_image_values(
    env: &mut JNIEnv,
    host: &HostRuntime,
    image_view: Option<&GlobalRef>,
    fallback: Option<&GlobalRef>,
    bytes: &[u8],
    source: &str,
    icon_size_dp: i32,
) {
    let (Some(image_view), Some(fallback)) = (image_view, fallback) else {
        return;
    };
    let bitmap = if !bytes.is_empty() {
        api::decode_bitmap(env, bytes).ok().flatten()
    } else {
        None
    };
    if let Some(mut bitmap) = bitmap {
        let (mut w, mut h) = api::bitmap_size(env, &bitmap);
        let scale_type_name = if icon_size_dp > 0 { "CENTER" } else { "FIT_CENTER" };
        if icon_size_dp > 0 {
            let max_px = dp(host.density, icon_size_dp as f32).max(1);
            let scale = (max_px as f64 / w.max(1) as f64).min(max_px as f64 / h.max(1) as f64);
            let scaled_w = ((w as f64 * scale).round() as i32).max(1);
            let scaled_h = ((h as f64 * scale).round() as i32).max(1);
            if scaled_w != w || scaled_h != h {
                if let Ok(scaled) = api::scale_bitmap(env, &bitmap, scaled_w, scaled_h) {
                    bitmap = scaled;
                    w = scaled_w;
                    h = scaled_h;
                }
            }
        }
        if let Ok(scale_type) = get_static_field(
            env,
            "android/widget/ImageView$ScaleType",
            scale_type_name,
            "Landroid/widget/ImageView$ScaleType;",
        )
        .and_then(ret_object)
        {
            let _ = api::call_void(
                env,
                image_view,
                "android/widget/ImageView",
                "setScaleType",
                "(Landroid/widget/ImageView$ScaleType;)V",
                &[JValue::Object(&scale_type)],
            );
        }
        let _ = api::call_void(
            env,
            image_view,
            "android/widget/ImageView",
            "setImageBitmap",
            "(Landroid/graphics/Bitmap;)V",
            &[JValue::Object(&bitmap)],
        );
        let _ = api::set_visibility(env, image_view, api::VIEW_VISIBLE);
        let _ = api::set_visibility(env, fallback, api::VIEW_GONE);
        let _ = (w, h);
    } else {
        if let Ok(fit) = get_static_field(
            env,
            "android/widget/ImageView$ScaleType",
            "FIT_CENTER",
            "Landroid/widget/ImageView$ScaleType;",
        )
        .and_then(ret_object)
        {
            let _ = api::call_void(
                env,
                image_view,
                "android/widget/ImageView",
                "setScaleType",
                "(Landroid/widget/ImageView$ScaleType;)V",
                &[JValue::Object(&fit)],
            );
        }
        let _ = api::call_void(
            env,
            image_view,
            "android/widget/ImageView",
            "setImageDrawable",
            "(Landroid/graphics/drawable/Drawable;)V",
            &[JValue::Object(&JObject::null())],
        );
        let _ = api::set_visibility(env, image_view, api::VIEW_GONE);
        let _ = api::set_text(env, fallback, source);
        let _ = api::set_visibility(
            env,
            fallback,
            if source.is_empty() {
                api::VIEW_GONE
            } else {
                api::VIEW_VISIBLE
            },
        );
    }
}

fn schedule_rich_initial_reset(host: &HostRuntime, handle: u64) {
    let generation = host
        .ui_state
        .rich_edits
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&handle)
        .filter(|state| state.initial_reset_pending && !state.user_edited)
        .map(|state| state.generation);
    let Some(generation) = generation else {
        return;
    };
    let _ = host.post_ui_delayed(0, move |env, host| {
        rich_initial_reset_pass(env, host, handle, 0, generation);
        Ok(())
    });
}

fn rich_initial_reset_pass(
    env: &mut JNIEnv,
    host: &HostRuntime,
    handle: u64,
    pass: i32,
    generation: u64,
) {
    let Some(view) = host.view_ref(handle) else {
        return;
    };
    if pass == 0 {
        let still_pending = {
            let rich = host
                .ui_state
                .rich_edits
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            match rich.get(&handle) {
                Some(state) => {
                    state.initial_reset_pending
                        && !state.user_edited
                        && state.generation == generation
                }
                None => false,
            }
        };
        if !still_pending {
            return;
        }
        let focused = api::call_bool(env, &view, "android/view/View", "hasFocus", "()Z", &[])
            .unwrap_or(false);
        if focused {
            if let Some(state) = host
                .ui_state
                .rich_edits
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get_mut(&handle)
            {
                state.initial_reset_pending = false;
                state.generation = state.generation.wrapping_add(1);
            }
            return;
        }
        let width = api::call_i32(env, &view, "android/view/View", "getWidth", "()I", &[]).unwrap_or(0);
        let height = api::call_i32(env, &view, "android/view/View", "getHeight", "()I", &[]).unwrap_or(0);
        if width <= 0 || height <= 0 {
            return;
        }
        {
            let mut rich = host
                .ui_state
                .rich_edits
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(state) = rich.get_mut(&handle) {
                if state.initial_reset_pending
                    && !state.user_edited
                    && state.generation == generation
                {
                    state.initial_reset_pending = false;
                    state.generation = state.generation.wrapping_add(1);
                } else {
                    return;
                }
            } else {
                return;
            }
        }
        if !api::get_text(env, &view).is_empty() {
            let _ = api::call_void(
                env,
                &view,
                "android/widget/TextView",
                "setSelection",
                "(I)V",
                &[JValue::Int(0)],
            );
        }
        let _ = api::call_void(
            env,
            &view,
            "android/view/View",
            "scrollTo",
            "(II)V",
            &[JValue::Int(0), JValue::Int(0)],
        );
        let _ = api::call_void(env, &view, "android/view/View", "setScrollX", "(I)V", &[JValue::Int(0)]);
        let _ = api::call_void(env, &view, "android/view/View", "setScrollY", "(I)V", &[JValue::Int(0)]);
        let _ = host.post_ui_delayed(0, move |env, host| {
            rich_initial_reset_pass(env, host, handle, 1, generation);
            Ok(())
        });
    } else {
        let user_edited = host
            .ui_state
            .rich_edits
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&handle)
            .is_some_and(|state| state.user_edited);
        let focused = api::call_bool(env, &view, "android/view/View", "hasFocus", "()Z", &[])
            .unwrap_or(false);
        if !user_edited && !focused {
            let _ = api::call_void(
                env,
                &view,
                "android/view/View",
                "scrollTo",
                "(II)V",
                &[JValue::Int(0), JValue::Int(0)],
            );
            let _ = api::call_void(env, &view, "android/view/View", "setScrollX", "(I)V", &[JValue::Int(0)]);
            let _ = api::call_void(env, &view, "android/view/View", "setScrollY", "(I)V", &[JValue::Int(0)]);
        }
    }
}

fn rich_layout_callback(env: &mut JNIEnv, host: &HostRuntime, handle: u64) {
    let pending = {
        let rich = host
            .ui_state
            .rich_edits
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        rich.get(&handle)
            .is_some_and(|state| state.initial_reset_pending && !state.user_edited)
    };
    if !pending {
        return;
    }
    let Some(view) = host.view_ref(handle) else {
        return;
    };
    let width = api::call_i32(env, &view, "android/view/View", "getWidth", "()I", &[]).unwrap_or(0);
    let height = api::call_i32(env, &view, "android/view/View", "getHeight", "()I", &[]).unwrap_or(0);
    let focused = api::call_bool(env, &view, "android/view/View", "hasFocus", "()Z", &[]).unwrap_or(false);
    if width > 0 && height > 0 && !focused {
        let _ = api::call_void(
            env,
            &view,
            "android/view/View",
            "scrollTo",
            "(II)V",
            &[JValue::Int(0), JValue::Int(0)],
        );
        schedule_rich_initial_reset(host, handle);
    }
}

struct SuppressedTextGuard<'a> {
    host: &'a HostRuntime,
    handle: u64,
}

impl<'a> SuppressedTextGuard<'a> {
    fn new(host: &'a HostRuntime, handle: u64) -> Self {
        host.ui_state
            .suppressed_text
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(handle);
        Self { host, handle }
    }
}

impl Drop for SuppressedTextGuard<'_> {
    fn drop(&mut self) {
        self.host
            .ui_state
            .suppressed_text
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.handle);
    }
}

fn is_near_black(color: i32) -> bool {
    let value = color as u32;
    let alpha = (value >> 24) & 0xff;
    let red = (value >> 16) & 0xff;
    let green = (value >> 8) & 0xff;
    let blue = value & 0xff;
    alpha >= 240 && red <= 8 && green <= 8 && blue <= 8
}

fn is_near_white(color: i32) -> bool {
    let value = color as u32;
    let alpha = (value >> 24) & 0xff;
    let red = (value >> 16) & 0xff;
    let green = (value >> 8) & 0xff;
    let blue = value & 0xff;
    alpha >= 240 && red >= 247 && green >= 247 && blue >= 247
}

fn spans_array<'local>(
    env: &mut JNIEnv<'local>,
    builder: &JObject<'_>,
    length: i32,
    class_name: &'static str,
) -> Result<jni::objects::JObjectArray<'local>, String> {
    let class = class_object(env, class_name)?;
    let array = api::call_obj(
        env,
        builder,
        "android/text/Spanned",
        "getSpans",
        "(IILjava/lang/Class;)[Ljava/lang/Object;",
        &[
            JValue::Int(0),
            JValue::Int(length),
            JValue::Object(class.as_obj()),
        ],
    )?;
    Ok(array.into())
}

fn normalize_rich_html<'local>(
    env: &mut JNIEnv<'local>,
    host: &HostRuntime,
    imported: &JObject<'local>,
) -> Result<JObject<'local>, String> {
    let builder = new_object(
        env,
        "android/text/SpannableStringBuilder",
        "(Ljava/lang/CharSequence;)V",
        &[JValue::Object(imported)],
    )?;
    let length = api::call_i32(env, &builder, "android/text/SpannableStringBuilder", "length", "()I", &[])?;
    let mut url_ranges: Vec<(i32, i32)> = Vec::new();
    let url_array = spans_array(env, &builder, length, "android/text/style/URLSpan")?;
    let url_count = env.get_array_length(&url_array).map_err(|e| format!("get_array_length: {e}"))?;
    for index in 0..url_count {
        let span = env
            .get_object_array_element(&url_array, index)
            .map_err(|e| format!("get_object_array_element: {e}"))?;
        if !span.is_null() {
            let start = api::call_i32(env, &builder, "android/text/Spanned", "getSpanStart", "(Ljava/lang/Object;)I", &[JValue::Object(&span)]).unwrap_or(-1);
            let end = api::call_i32(env, &builder, "android/text/Spanned", "getSpanEnd", "(Ljava/lang/Object;)I", &[JValue::Object(&span)]).unwrap_or(-1);
            if start >= 0 && end >= 0 {
                url_ranges.push((start, end));
            }
        }
        let _ = env.delete_local_ref(span);
    }
    let _ = env.delete_local_ref(JObject::from(url_array));
    if host.android_theme.dark {
        let backgrounds = spans_array(env, &builder, length, "android/text/style/BackgroundColorSpan")?;
        let count = env.get_array_length(&backgrounds).map_err(|e| format!("get_array_length: {e}"))?;
        for index in 0..count {
            let span = env
                .get_object_array_element(&backgrounds, index)
                .map_err(|e| format!("get_object_array_element: {e}"))?;
            if !span.is_null() {
                let color = api::call_i32(env, &span, "android/text/style/BackgroundColorSpan", "getBackgroundColor", "()I", &[]).unwrap_or(0);
                if is_near_white(color) {
                    let start = api::call_i32(env, &builder, "android/text/Spanned", "getSpanStart", "(Ljava/lang/Object;)I", &[JValue::Object(&span)]).unwrap_or(0);
                    let end = api::call_i32(env, &builder, "android/text/Spanned", "getSpanEnd", "(Ljava/lang/Object;)I", &[JValue::Object(&span)]).unwrap_or(0);
                    let flags = api::call_i32(env, &builder, "android/text/Spanned", "getSpanFlags", "(Ljava/lang/Object;)I", &[JValue::Object(&span)]).unwrap_or(0);
                    let replacement = new_object(
                        env,
                        "android/text/style/BackgroundColorSpan",
                        "(I)V",
                        &[JValue::Int(host.android_theme.background)],
                    )?;
                    api::call_void(env, &builder, "android/text/Spannable", "removeSpan", "(Ljava/lang/Object;)V", &[JValue::Object(&span)])?;
                    api::call_void(
                        env,
                        &builder,
                        "android/text/Spannable",
                        "setSpan",
                        "(Ljava/lang/Object;III)V",
                        &[JValue::Object(&replacement), JValue::Int(start), JValue::Int(end), JValue::Int(flags)],
                    )?;
                    let _ = env.delete_local_ref(replacement);
                }
            }
            let _ = env.delete_local_ref(span);
        }
        let _ = env.delete_local_ref(JObject::from(backgrounds));
        let foregrounds = spans_array(env, &builder, length, "android/text/style/ForegroundColorSpan")?;
        let count = env.get_array_length(&foregrounds).map_err(|e| format!("get_array_length: {e}"))?;
        for index in 0..count {
            let span = env
                .get_object_array_element(&foregrounds, index)
                .map_err(|e| format!("get_object_array_element: {e}"))?;
            if !span.is_null() {
                let color = api::call_i32(env, &span, "android/text/style/ForegroundColorSpan", "getForegroundColor", "()I", &[]).unwrap_or(0);
                if is_near_black(color) {
                    let start = api::call_i32(env, &builder, "android/text/Spanned", "getSpanStart", "(Ljava/lang/Object;)I", &[JValue::Object(&span)]).unwrap_or(0);
                    let end = api::call_i32(env, &builder, "android/text/Spanned", "getSpanEnd", "(Ljava/lang/Object;)I", &[JValue::Object(&span)]).unwrap_or(0);
                    let flags = api::call_i32(env, &builder, "android/text/Spanned", "getSpanFlags", "(Ljava/lang/Object;)I", &[JValue::Object(&span)]).unwrap_or(0);
                    let overlaps = url_ranges.iter().any(|&(s, e)| s < end && start < e);
                    let replacement_color = if overlaps {
                        host.android_theme.link
                    } else {
                        host.android_theme.foreground
                    };
                    let replacement = new_object(
                        env,
                        "android/text/style/ForegroundColorSpan",
                        "(I)V",
                        &[JValue::Int(replacement_color)],
                    )?;
                    api::call_void(env, &builder, "android/text/Spannable", "removeSpan", "(Ljava/lang/Object;)V", &[JValue::Object(&span)])?;
                    api::call_void(
                        env,
                        &builder,
                        "android/text/Spannable",
                        "setSpan",
                        "(Ljava/lang/Object;III)V",
                        &[JValue::Object(&replacement), JValue::Int(start), JValue::Int(end), JValue::Int(flags)],
                    )?;
                    let _ = env.delete_local_ref(replacement);
                }
            }
            let _ = env.delete_local_ref(span);
        }
        let _ = env.delete_local_ref(JObject::from(foregrounds));
    }
    let links = spans_array(env, &builder, length, "android/text/style/URLSpan")?;
    let link_count = env.get_array_length(&links).map_err(|e| format!("get_array_length: {e}"))?;
    for index in 0..link_count {
        local_frame(env, |env| -> Result<(), String> {
            let span = env
                .get_object_array_element(&links, index)
                .map_err(|e| format!("get_object_array_element: {e}"))?;
            if !span.is_null() {
                let start = api::call_i32(env, &builder, "android/text/Spanned", "getSpanStart", "(Ljava/lang/Object;)I", &[JValue::Object(&span)]).unwrap_or(0);
                let end = api::call_i32(env, &builder, "android/text/Spanned", "getSpanEnd", "(Ljava/lang/Object;)I", &[JValue::Object(&span)]).unwrap_or(0);
                let flags = api::call_i32(env, &builder, "android/text/Spanned", "getSpanFlags", "(Ljava/lang/Object;)I", &[JValue::Object(&span)]).unwrap_or(0);
                let url = api::call_obj(env, &span, "android/text/style/URLSpan", "getURL", "()Ljava/lang/String;", &[])
                    .ok()
                    .and_then(|value| to_string(env, &value))
                    .unwrap_or_default();
                api::call_void(env, &builder, "android/text/Spannable", "removeSpan", "(Ljava/lang/Object;)V", &[JValue::Object(&span)])?;
                if !url.is_empty() {
                    let url_obj: JObject = jstring(env, &url)?.into();
                    let replacement = new_object(
                        env,
                        "dev/rsfusion/android/host/AndroidHost$HostLinkSpan",
                        "(Ljava/lang/String;Ldev/rsfusion/android/host/AndroidHost;I)V",
                        &[
                            JValue::Object(&url_obj),
                            JValue::Object(host.ui.as_obj()),
                            JValue::Int(host.android_theme.link),
                        ],
                    )?;
                    api::call_void(
                        env,
                        &builder,
                        "android/text/Spannable",
                        "setSpan",
                        "(Ljava/lang/Object;III)V",
                        &[
                            JValue::Object(&replacement),
                            JValue::Int(start),
                            JValue::Int(end),
                            JValue::Int(flags | 33),
                        ],
                    )?;
                }
            }
            Ok(())
        })?;
    }
    let _ = env.delete_local_ref(JObject::from(links));
    Ok(builder)
}

fn show_spin_values(env: &mut JNIEnv, field: Option<&GlobalRef>, text: &str) {
    if let Some(field) = field {
        if api::get_text(env, field) != text {
            let _ = api::set_text(env, field, text);
            let _ = api::call_void(
                env,
                field,
                "android/widget/EditText",
                "setSelection",
                "(I)V",
                &[JValue::Int(text.encode_utf16().count().min(i32::MAX as usize) as i32)],
            );
        }
    }
}

// ---- Creation --------------------------------------------------------------

pub(super) fn create(
    backend: &mut AndroidBackend,
    id: EltId,
    handle: u64,
    kind: i32,
    parent: Option<u64>,
    window: u64,
) -> bool {
    let Some(host) = backend.host.clone() else {
        return false;
    };
    let theme = host.android_theme.clone();
    let initial = State::new(theme.foreground);
    let result = host.call_ui(move |env, host| {
        let mut state = initial;
        let view: JObject = match kind {
            KIND_CONTAINER => {
                let view = api::new_view(env, "android/widget/FrameLayout", host)?;
                api::call_void(env, &view, "android/view/ViewGroup", "setClipChildren", "(Z)V", &[JValue::Bool(1)])?;
                view
            }
            KIND_BUTTON => {
                let view = api::new_view(env, "android/widget/Button", host)?;
                api::call_void(env, &view, "android/widget/Button", "setAllCaps", "(Z)V", &[JValue::Bool(0)])?;
                let listener = api::listener_click(env, host, handle)?;
                set_on_click(env, &view, &listener)?;
                let focus = api::listener_focus(env, host, handle)?;
                set_on_focus(env, &view, &focus)?;
                state.default_text_color = text_view_current_color(env, &view, theme.foreground);
                view
            }
            KIND_TEXT => {
                let view = api::new_view(env, "android/widget/TextView", host)?;
                let center_v = api::gravity(env, "CENTER_VERTICAL");
                api::set_gravity(env, &view, "android/widget/TextView", center_v | GRAVITY_START)?;
                api::set_text(env, &view, "")?;
                let focus = api::listener_focus(env, host, handle)?;
                set_on_focus(env, &view, &focus)?;
                state.default_text_color = text_view_current_color(env, &view, theme.foreground);
                view
            }
            KIND_TEXT_FIELD | KIND_TEXT_AREA => {
                let view = api::new_view(env, "android/widget/EditText", host)?;
                let multiline = kind == KIND_TEXT_AREA;
                setup_edit_text(env, host, &view, multiline)?;
                let watcher = api::listener_text_watcher(env, host, handle)?;
                set_text_watcher(env, &view, &watcher)?;
                let focus = api::listener_focus(env, host, handle)?;
                set_on_focus(env, &view, &focus)?;
                state.default_text_color = text_view_current_color(env, &view, theme.foreground);
                view
            }
            KIND_RICH_TEXT_AREA => {
                let view = api::new_view(env, "android/widget/EditText", host)?;
                setup_edit_text(env, host, &view, true)?;
                api::set_text_color(env, &view, theme.foreground)?;
                api::call_void(env, &view, "android/widget/TextView", "setHintTextColor", "(I)V", &[JValue::Int(theme.muted_foreground)])?;
                api::call_void(env, &view, "android/widget/TextView", "setLinkTextColor", "(I)V", &[JValue::Int(theme.link)])?;
                api::call_void(env, &view, "android/widget/TextView", "setHighlightColor", "(I)V", &[JValue::Int(theme.selection)])?;
                api::call_void(env, &view, "android/widget/TextView", "setLinksClickable", "(Z)V", &[JValue::Bool(1)])?;
                if let Ok(movement) = call_static_method(
                    env,
                    "android/text/method/LinkMovementMethod",
                    "getInstance",
                    "()Landroid/text/method/MovementMethod;",
                    &[],
                )
                .and_then(ret_object)
                {
                    api::call_void(
                        env,
                        &view,
                        "android/widget/TextView",
                        "setMovementMethod",
                        "(Landroid/text/method/MovementMethod;)V",
                        &[JValue::Object(&movement)],
                    )?;
                }
                let watcher = api::listener_html_text_watcher(env, host, handle)?;
                set_text_watcher(env, &view, &watcher)?;
                let focus = api::listener_focus(env, host, handle)?;
                set_on_focus(env, &view, &focus)?;
                let layout_cb = host.register_callback(move |env, host, _i, _l, _d, _t| {
                    rich_layout_callback(env, host, handle);
                });
                state.callback_ids.push(layout_cb);
                if let Ok(layout_listener) = api::listener_layout_change(env, host, layout_cb) {
                    let _ = api::call_void(
                        env,
                        &view,
                        "android/view/View",
                        "addOnLayoutChangeListener",
                        "(Landroid/view/View$OnLayoutChangeListener;)V",
                        &[JValue::Object(&layout_listener)],
                    );
                }
                state.default_text_color = text_view_current_color(env, &view, theme.foreground);
                view
            }
            KIND_CHECK_BOX | KIND_RADIO_BUTTON => {
                let class = if kind == KIND_CHECK_BOX {
                    "android/widget/CheckBox"
                } else {
                    "android/widget/RadioButton"
                };
                let view = api::new_view(env, class, host)?;
                api::set_minimum_size(env, &view, 0, dp(host.density, 48.0))?;
                if kind == KIND_CHECK_BOX {
                    let listener = api::listener_checked(env, host, handle)?;
                    api::call_void(
                        env,
                        &view,
                        "android/widget/CompoundButton",
                        "setOnCheckedChangeListener",
                        "(Landroid/widget/CompoundButton$OnCheckedChangeListener;)V",
                        &[JValue::Object(&listener)],
                    )?;
                } else {
                    let listener = api::listener_click(env, host, handle)?;
                    set_on_click(env, &view, &listener)?;
                }
                let focus = api::listener_focus(env, host, handle)?;
                set_on_focus(env, &view, &focus)?;
                state.default_text_color = text_view_current_color(env, &view, theme.foreground);
                view
            }
            KIND_COMBO_BOX => {
                let spinner = api::new_view(env, "android/widget/Spinner", host)?;
                api::set_minimum_size(env, &spinner, 0, dp(host.density, 48.0))?;
                api::set_padding(env, &spinner, dp(host.density, 12.0), 0, dp(host.density, 36.0), 0)?;
                let bg = combo_box_background(env, host, theme.surface)?;
                api::set_background_drawable(env, &spinner, Some(&bg))?;
                let layout_id = get_static_field(env, "android/R$layout", "simple_spinner_item", "I")
                    .and_then(ret_int)?;
                let dropdown_id = get_static_field(env, "android/R$layout", "simple_spinner_dropdown_item", "I")
                    .and_then(ret_int)?;
                let empty = string_array(env, &[])?;
                let adapter = api::call_obj(
                    env,
                    host.ui.as_obj(),
                    "dev/rsfusion/android/host/AndroidHost",
                    "newColorArrayAdapter",
                    "(I[Ljava/lang/String;I)Ldev/rsfusion/android/host/AndroidHost$ColorArrayAdapter;",
                    &[JValue::Int(layout_id), JValue::Object(&empty), JValue::Int(theme.foreground)],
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
                let listener = api::listener_item_selected(env, host, handle)?;
                api::call_void(
                    env,
                    &spinner,
                    "android/widget/AdapterView",
                    "setOnItemSelectedListener",
                    "(Landroid/widget/AdapterView$OnItemSelectedListener;)V",
                    &[JValue::Object(&listener)],
                )?;
                let focus = api::listener_focus(env, host, handle)?;
                set_on_focus(env, &spinner, &focus)?;
                state.combo_adapter = Some(global_ref(env, &adapter)?);
                state.combo_spinner = Some(global_ref(env, &spinner)?);
                spinner
            }
            KIND_LIST_BOX => {
                let list = api::new_view(env, "android/widget/ListView", host)?;
                api::call_void(env, &list, "android/widget/ListView", "setChoiceMode", "(I)V", &[JValue::Int(1)])?;
                api::call_void(env, &list, "android/widget/ListView", "setItemsCanFocus", "(Z)V", &[JValue::Bool(0)])?;
                let layout_id = get_static_field(env, "android/R$layout", "simple_list_item_1", "I")
                    .and_then(ret_int)?;
                let empty = string_array(env, &[])?;
                let adapter = api::call_obj(
                    env,
                    host.ui.as_obj(),
                    "dev/rsfusion/android/host/AndroidHost",
                    "newColorArrayAdapter",
                    "(I[Ljava/lang/String;I)Ldev/rsfusion/android/host/AndroidHost$ColorArrayAdapter;",
                    &[JValue::Int(layout_id), JValue::Object(&empty), JValue::Int(theme.foreground)],
                )?;
                api::call_void(
                    env,
                    &list,
                    "android/widget/ListView",
                    "setAdapter",
                    "(Landroid/widget/ListAdapter;)V",
                    &[JValue::Object(&adapter)],
                )?;
                let listener = api::listener_list_click(env, host, handle)?;
                api::call_void(
                    env,
                    &list,
                    "android/widget/AdapterView",
                    "setOnItemClickListener",
                    "(Landroid/widget/AdapterView$OnItemClickListener;)V",
                    &[JValue::Object(&listener)],
                )?;
                let focus = api::listener_focus(env, host, handle)?;
                set_on_focus(env, &list, &focus)?;
                state.list_adapter = Some(global_ref(env, &adapter)?);
                state.list_view = Some(global_ref(env, &list)?);
                list
            }
            KIND_PROGRESS_BAR => {
                let container = api::new_view(env, "android/widget/FrameLayout", host)?;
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
                api::call_void(env, &bar, "android/widget/ProgressBar", "setMax", "(I)V", &[JValue::Int(1000)])?;
                api::call_void(env, &bar, "android/widget/ProgressBar", "setProgress", "(I)V", &[JValue::Int(0)])?;
                let center_v = api::gravity(env, "CENTER_VERTICAL");
                let bar_params = frame_params(env, match_parent(), dp(host.density, 8.0).max(1), center_v)?;
                api::add_view(env, &container, &bar, Some(&bar_params))?;
                let label = api::new_view(env, "android/widget/TextView", host)?;
                let center = api::gravity(env, "CENTER");
                api::set_gravity(env, &label, "android/widget/TextView", center)?;
                api::call_void(env, &label, "android/widget/TextView", "setTextSize", "(IF)V", &[JValue::Int(2), JValue::Float(12.0)])?;
                api::set_text_color(env, &label, theme.foreground)?;
                api::set_text(env, &label, "0%")?;
                api::call_void(env, &label, "android/widget/TextView", "setIncludeFontPadding", "(Z)V", &[JValue::Bool(0)])?;
                api::set_visibility(env, &label, api::VIEW_GONE)?;
                let label_params = frame_params(env, match_parent(), match_parent(), 0)?;
                api::add_view(env, &container, &label, Some(&label_params))?;
                state.progress_bar = Some(global_ref(env, &bar)?);
                state.progress_label = Some(global_ref(env, &label)?);
                container
            }
            KIND_SLIDER => {
                let seek = api::new_view(env, "android/widget/SeekBar", host)?;
                api::call_void(env, &seek, "android/widget/ProgressBar", "setMax", "(I)V", &[JValue::Int(99)])?;
                api::call_void(env, &seek, "android/widget/ProgressBar", "setProgress", "(I)V", &[JValue::Int(0)])?;
                let listener = api::listener_slider(env, host, handle)?;
                api::call_void(
                    env,
                    &seek,
                    "android/widget/SeekBar",
                    "setOnSeekBarChangeListener",
                    "(Landroid/widget/SeekBar$OnSeekBarChangeListener;)V",
                    &[JValue::Object(&listener)],
                )?;
                let focus = api::listener_focus(env, host, handle)?;
                set_on_focus(env, &seek, &focus)?;
                state.seek_bar = Some(global_ref(env, &seek)?);
                seek
            }
            KIND_SPIN_BOX | KIND_DOUBLE_SPIN_BOX => {
                let is_double = kind == KIND_DOUBLE_SPIN_BOX;
                let container = api::new_view(env, "android/widget/LinearLayout", host)?;
                api::call_void(env, &container, "android/widget/LinearLayout", "setOrientation", "(I)V", &[JValue::Int(0)])?;
                let field = api::new_view(env, "android/widget/EditText", host)?;
                setup_spin_field(env, host, &field, handle, is_double)?;
                let initial = if is_double {
                    format_double(state.dspin_value, state.dspin_decimals)
                } else {
                    state.spin_value.to_string()
                };
                api::set_text(env, &field, &initial)?;
                let field_bg = clone_default_bg(env, host, &field);
                let field_color = text_view_current_color(env, &field, theme.foreground);
                let stepper = api::new_view(env, "android/widget/LinearLayout", host)?;
                api::call_void(env, &stepper, "android/widget/LinearLayout", "setOrientation", "(I)V", &[JValue::Int(0)])?;
                let plus = compact_button(env, host, "+")?;
                let minus = compact_button(env, host, "-")?;
                let plus_color = text_view_current_color(env, &plus, theme.foreground);
                let plus_cb = host.register_callback(move |_env, host, _i, _l, _d, _t| {
                    host.shared.push_event(NativeEvent::SpinNudge(handle, 1));
                });
                let minus_cb = host.register_callback(move |_env, host, _i, _l, _d, _t| {
                    host.shared.push_event(NativeEvent::SpinNudge(handle, -1));
                });
                state.callback_ids.push(plus_cb);
                state.callback_ids.push(minus_cb);
                let plus_listener = api::listener_ui_click(env, host, plus_cb, 0)?;
                let minus_listener = api::listener_ui_click(env, host, minus_cb, 0)?;
                set_on_click(env, &plus, &plus_listener)?;
                set_on_click(env, &minus, &minus_listener)?;
                let field_params = linear_params(env, 0, match_parent(), 1.0)?;
                let minus_params = linear_params(env, 0, match_parent(), 1.0)?;
                let plus_params = linear_params(env, 0, match_parent(), 1.0)?;
                let stepper_params = linear_params(env, dp(host.density, 96.0), match_parent(), 0.0)?;
                api::add_view(env, &container, &field, Some(&field_params))?;
                api::add_view(env, &stepper, &minus, Some(&minus_params))?;
                api::add_view(env, &stepper, &plus, Some(&plus_params))?;
                api::add_view(env, &container, &stepper, Some(&stepper_params))?;
                if is_double {
                    state.dspin_field = Some(global_ref(env, &field)?);
                    state.dspin_plus = Some(global_ref(env, &plus)?);
                    state.dspin_minus = Some(global_ref(env, &minus)?);
                    state.dspin_field_default_bg = field_bg;
                    state.dspin_field_default_text_color = field_color;
                    state.dspin_button_default_text_color = plus_color;
                } else {
                    state.spin_field = Some(global_ref(env, &field)?);
                    state.spin_plus = Some(global_ref(env, &plus)?);
                    state.spin_minus = Some(global_ref(env, &minus)?);
                    state.spin_field_default_bg = field_bg;
                    state.spin_field_default_text_color = field_color;
                    state.spin_button_default_text_color = plus_color;
                }
                container
            }
            KIND_DATE_PICKER | KIND_TIME_PICKER => {
                let is_date = kind == KIND_DATE_PICKER;
                if is_date {
                    let (y, m, d) = current_date_values(env);
                    state.date_year = y;
                    state.date_month = m;
                    state.date_day = d;
                } else {
                    let (h, m, s) = current_time_values(env);
                    state.time_hour = h;
                    state.time_minute = m;
                    state.time_second = s;
                }
                let container = api::new_view(env, "android/widget/FrameLayout", host)?;
                let field = api::new_view(env, "android/widget/Button", host)?;
                api::call_void(env, &field, "android/widget/Button", "setAllCaps", "(Z)V", &[JValue::Bool(0)])?;
                let center_v = api::gravity(env, "CENTER_VERTICAL");
                api::set_gravity(env, &field, "android/widget/TextView", GRAVITY_START | center_v)?;
                api::set_padding(env, &field, dp(host.density, 12.0), 0, dp(host.density, 12.0), 0)?;
                api::set_minimum_size(env, &field, 0, dp(host.density, 48.0))?;
                api::call_void(env, &field, "android/view/View", "setFocusable", "(Z)V", &[JValue::Bool(1)])?;
                api::call_void(env, &field, "android/view/View", "setFocusableInTouchMode", "(Z)V", &[JValue::Bool(1)])?;
                let initial = if is_date {
                    format_date(state.date_year, state.date_month, state.date_day)
                } else {
                    format_time(state.time_hour, state.time_minute, state.time_second)
                };
                api::set_text(env, &field, &initial)?;
                api::set_content_description(env, &field, if is_date { "Date" } else { "Time" })?;
                let click = api::listener_click(env, host, handle)?;
                set_on_click(env, &field, &click)?;
                let focus = api::listener_focus(env, host, handle)?;
                set_on_focus(env, &field, &focus)?;
                let params = frame_params(env, match_parent(), match_parent(), 0)?;
                api::add_view(env, &container, &field, Some(&params))?;
                let bg = clone_default_bg(env, host, &field);
                let color = text_view_current_color(env, &field, theme.foreground);
                state.picker_button = Some(global_ref(env, &field)?);
                state.picker_button_default_bg = bg;
                state.picker_button_default_text_color = color;
                container
            }
            KIND_IMAGE => {
                let container = api::new_view(env, "android/widget/FrameLayout", host)?;
                let image = api::new_view(env, "android/widget/ImageView", host)?;
                if let Ok(scale_type) = get_static_field(
                    env,
                    "android/widget/ImageView$ScaleType",
                    "FIT_CENTER",
                    "Landroid/widget/ImageView$ScaleType;",
                )
                .and_then(ret_object)
                {
                    api::call_void(
                        env,
                        &image,
                        "android/widget/ImageView",
                        "setScaleType",
                        "(Landroid/widget/ImageView$ScaleType;)V",
                        &[JValue::Object(&scale_type)],
                    )?;
                }
                api::set_visibility(env, &image, api::VIEW_GONE)?;
                let fallback = api::new_view(env, "android/widget/TextView", host)?;
                api::set_text_color(env, &fallback, theme.foreground)?;
                let top = api::gravity(env, "TOP");
                api::set_gravity(env, &fallback, "android/widget/TextView", top | GRAVITY_START)?;
                api::set_visibility(env, &fallback, api::VIEW_GONE)?;
                let image_params = frame_params(env, match_parent(), match_parent(), 0)?;
                let fallback_params = frame_params(env, match_parent(), match_parent(), 0)?;
                api::add_view(env, &container, &image, Some(&image_params))?;
                api::add_view(env, &container, &fallback, Some(&fallback_params))?;
                state.image_view = Some(global_ref(env, &image)?);
                state.image_fallback = Some(global_ref(env, &fallback)?);
                container
            }
            KIND_HYPERLINK => {
                let view = api::new_view(env, "android/widget/TextView", host)?;
                let center_v = api::gravity(env, "CENTER_VERTICAL");
                api::set_gravity(env, &view, "android/widget/TextView", center_v | GRAVITY_START)?;
                api::call_void(env, &view, "android/view/View", "setClickable", "(Z)V", &[JValue::Bool(1)])?;
                api::call_void(env, &view, "android/view/View", "setFocusable", "(Z)V", &[JValue::Bool(1)])?;
                let flags = api::call_i32(env, &view, "android/widget/TextView", "getPaintFlags", "()I", &[])?;
                api::call_void(env, &view, "android/widget/TextView", "setPaintFlags", "(I)V", &[JValue::Int(flags | 8)])?;
                api::set_text_color(env, &view, theme.link)?;
                let listener = api::listener_click(env, host, handle)?;
                set_on_click(env, &view, &listener)?;
                let focus = api::listener_focus(env, host, handle)?;
                set_on_focus(env, &view, &focus)?;
                state.default_text_color = theme.link;
                view
            }
            KIND_H_LINE | KIND_V_LINE => {
                let cell = api::new_view(env, "android/widget/FrameLayout", host)?;
                api::call_void(env, &cell, "android/view/ViewGroup", "setClipChildren", "(Z)V", &[JValue::Bool(1)])?;
                let line = api::new_view(env, "android/view/View", host)?;
                api::set_background_color(env, &line, theme.border)?;
                let params = if kind == KIND_H_LINE {
                    let center_v = api::gravity(env, "CENTER_VERTICAL");
                    frame_params(env, match_parent(), dp(host.density, 1.0).max(1), center_v)?
                } else {
                    let center_h = api::gravity(env, "CENTER_HORIZONTAL");
                    frame_params(env, dp(host.density, 1.0).max(1), match_parent(), center_h)?
                };
                api::add_view(env, &cell, &line, Some(&params))?;
                state.line_view = Some(global_ref(env, &line)?);
                state.default_text_color = theme.border;
                cell
            }
            KIND_SPACER => api::new_view(env, "android/view/View", host)?,
            _ => api::new_view(env, "android/widget/FrameLayout", host)?,
        };
        let global = global_ref(env, &view)?;
        state.default_background = clone_default_bg(env, host, &view);
        let target = if window != 0 {
            host.view_ref(window)
                .unwrap_or_else(|| host.content.clone())
        } else {
            host.content.clone()
        };
        let top_left = api::gravity(env, "TOP") | api::gravity(env, "LEFT");
        let params = frame_params(env, 0, 0, top_left)?;
        api::add_view(env, &target, &view, Some(&params))?;
        Ok((global, state))
    });
    let Ok((view, state)) = result else {
        support::log_error("native widget creation failed");
        return false;
    };
    host.ui_state
        .views
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(
            handle,
            super::super::runtime::ViewEntry {
                view,
                parent,
                window,
            },
        );
    if matches!(kind, KIND_SPIN_BOX | KIND_DOUBLE_SPIN_BOX) {
        let target = if kind == KIND_SPIN_BOX {
            state.spin_field.clone()
        } else {
            state.dspin_field.clone()
        };
        if let Some(target) = target {
            bridge::register_focus_target(&host, handle, target);
        }
    } else if matches!(kind, KIND_DATE_PICKER | KIND_TIME_PICKER) {
        if let Some(button) = state.picker_button.clone() {
            bridge::register_focus_target(&host, handle, button);
        }
    } else if kind == KIND_RICH_TEXT_AREA {
        host.ui_state
            .rich_edits
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(
                handle,
                RichEditState {
                    user_edited: false,
                    initial_reset_pending: false,
                    generation: 0,
                },
            );
    }
    backend.widget_states.insert(id, state);
    true
}

pub(in crate::ports::android) fn apply_focus_selection(
    backend: &AndroidBackend,
    id: EltId,
    handle: u64,
) {
    let Some(host) = backend.host.clone() else {
        return;
    };
    let Some(state) = backend.widget_states.get(&id).cloned() else {
        return;
    };
    if !state.sel_set {
        return;
    }
    let _ = host.post_ui(move |env, host| {
        if let Some(view) = host.view_ref(handle) {
            apply_selection_values(env, &view, state.sel_mode, state.sel_start, state.sel_end);
        }
        Ok(())
    });
}

// ---- Property application --------------------------------------------------

fn native_apply(
    backend: &mut AndroidBackend,
    id: EltId,
    handle: u64,
    kind: i32,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    let Some(host) = backend.host.clone() else {
        return false;
    };
    let result = match (prop, value) {
        (PropKind::Text, PropValue::Text(text)) => {
            let Some(state) = backend.widget_states.get_mut(&id) else {
                return false;
            };
            match kind {
                KIND_BUTTON | KIND_TEXT | KIND_CHECK_BOX | KIND_RADIO_BUTTON | KIND_HYPERLINK => {
                    state.last_text = text.clone();
                    let text = text.clone();
                    let _ = host.post_ui(move |env, host| {
                        if let Some(view) = host.view_ref(handle) {
                            api::set_text(env, &view, &text)?;
                        }
                        Ok(())
                    });
                }
                KIND_TEXT_FIELD | KIND_TEXT_AREA => {
                    state.last_text = text.clone();
                    let state = state.clone();
                    let text = text.clone();
                    let _ = host.post_ui(move |env, host| {
                        if let Some(view) = host.view_ref(handle) {
                            set_edit_text_and_selection(env, &view, &text, &state);
                        }
                        Ok(())
                    });
                }
                KIND_RICH_TEXT_AREA => {
                    if state.rich_loaded && state.last_text == *text {
                        return true;
                    }
                    state.last_text = text.clone();
                    let first = !state.rich_loaded;
                    state.rich_loaded = true;
                    if first {
                        let mut rich = host
                            .ui_state
                            .rich_edits
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        let entry = rich.entry(handle).or_insert(RichEditState {
                            user_edited: false,
                            initial_reset_pending: false,
                            generation: 0,
                        });
                        entry.initial_reset_pending = true;
                        entry.generation = entry.generation.wrapping_add(1);
                    }
                    let html = text.clone();
                    let _ = host.post_ui(move |env, host| {
                        if let Some(view) = host.view_ref(handle) {
                            let applied = {
                                let _guard = SuppressedTextGuard::new(host, handle);
                                (|| -> Result<(), String> {
                                    let html_value = jstring(env, &html)?;
                                    let html_obj: JObject = html_value.into();
                                    let spanned = call_static_method(
                                        env,
                                        "android/text/Html",
                                        "fromHtml",
                                        "(Ljava/lang/String;I)Landroid/text/Spanned;",
                                        &[JValue::Object(&html_obj), JValue::Int(0)],
                                    )
                                    .and_then(ret_object);
                                    match spanned {
                                        Ok(spanned) if !spanned.is_null() => {
                                            let rendered = match normalize_rich_html(env, host, &spanned) {
                                                Ok(normalized) => normalized,
                                                Err(err) => {
                                                    support::log_warn(&format!(
                                                        "rich text HTML normalize failed: {err}"
                                                    ));
                                                    spanned
                                                }
                                            };
                                            api::call_void(
                                                env,
                                                &view,
                                                "android/widget/TextView",
                                                "setText",
                                                "(Ljava/lang/CharSequence;)V",
                                                &[JValue::Object(&rendered)],
                                            )?;
                                        }
                                        _ => {
                                            api::set_text(env, &view, &html)?;
                                        }
                                    }
                                    Ok(())
                                })()
                            };
                            applied?;
                            if first {
                                schedule_rich_initial_reset(host, handle);
                            }
                        }
                        Ok(())
                    });
                }
                KIND_COMBO_BOX => {
                    state.last_text = text.clone();
                    state.combo_desired_text = text.clone();
                    let chosen = state
                        .options
                        .iter()
                        .position(|option| option == text)
                        .map(|index| index as i32)
                        .unwrap_or(-1);
                    if chosen >= 0 {
                        state.combo_selection = chosen;
                        let spinner = state.combo_spinner.clone();
                        let chosen = chosen;
                        let _ = host.post_ui(move |env, _host| {
                            if let Some(spinner) = spinner {
                                api::call_void(
                                    env,
                                    &spinner,
                                    "android/widget/AdapterView",
                                    "setSelection",
                                    "(I)V",
                                    &[JValue::Int(chosen)],
                                )?;
                            }
                            Ok(())
                        });
                    }
                }
                KIND_DATE_PICKER => {
                    state.last_text = text.clone();
                    if let Some((year, month, day)) = parse_date_text(text) {
                        state.date_year = year;
                        state.date_month = month;
                        state.date_day = day;
                        let button = state.picker_button.clone();
                        let formatted = format_date(year, month, day);
                        let _ = host.post_ui(move |env, _host| {
                            if let Some(button) = button {
                                api::set_text(env, &button, &formatted)?;
                            }
                            Ok(())
                        });
                    }
                }
                KIND_TIME_PICKER => {
                    state.last_text = text.clone();
                    if let Some((hour, minute, second)) = parse_time_text(text) {
                        state.time_hour = hour;
                        state.time_minute = minute;
                        state.time_second = second;
                        let button = state.picker_button.clone();
                        let formatted = format_time(hour, minute, second);
                        let _ = host.post_ui(move |env, _host| {
                            if let Some(button) = button {
                                api::set_text(env, &button, &formatted)?;
                            }
                            Ok(())
                        });
                    }
                }
                KIND_IMAGE => {
                    state.last_text = text.clone();
                    state.image_source = text.clone();
                    state.image_bytes = crate::icon::icon_bytes(text)
                        .map(|bytes| bytes.to_vec())
                        .unwrap_or_default();
                    let state = state.clone();
                    let _ = host.post_ui(move |env, host| {
                        apply_image_values(
                            env,
                            host,
                            state.image_view.as_ref(),
                            state.image_fallback.as_ref(),
                            &state.image_bytes,
                            &state.image_source,
                            state.icon_size_dp,
                        );
                        Ok(())
                    });
                }
                _ => {}
            }
            true
        }
        (PropKind::Placeholder, PropValue::Text(text))
            if matches!(kind, KIND_TEXT_FIELD | KIND_TEXT_AREA | KIND_RICH_TEXT_AREA) =>
        {
            let text = text.clone();
            let _ = host.post_ui(move |env, host| {
                if let Some(view) = host.view_ref(handle) {
                    let value = jstring(env, &text)?;
                    let obj: JObject = value.into();
                    api::call_void(
                        env,
                        &view,
                        "android/widget/TextView",
                        "setHint",
                        "(Ljava/lang/CharSequence;)V",
                        &[JValue::Object(&obj)],
                    )?;
                }
                Ok(())
            });
            true
        }
        (PropKind::Password, PropValue::Bool(password))
            if matches!(kind, KIND_TEXT_FIELD | KIND_TEXT_AREA) =>
        {
            let Some(state) = backend.widget_states.get_mut(&id) else {
                return false;
            };
            state.password = *password;
            let state = state.clone();
            let _ = host.post_ui(move |env, host| {
                if let Some(view) = host.view_ref(handle) {
                    apply_password_values(env, host, &view, &state, kind);
                }
                Ok(())
            });
            true
        }
        (PropKind::SelRange, PropValue::SelRange(range))
            if matches!(kind, KIND_TEXT_FIELD | KIND_TEXT_AREA) =>
        {
            let Some(state) = backend.widget_states.get_mut(&id) else {
                return false;
            };
            let (mode, start, end) = match range {
                SelRange::None => (0, 0, 0),
                SelRange::All => (1, 0, 0),
                SelRange::Range(start, end) => (
                    2,
                    (*start).min(i32::MAX as usize) as i32,
                    (*end).min(i32::MAX as usize) as i32,
                ),
            };
            state.sel_mode = mode;
            state.sel_start = start.max(0);
            state.sel_end = end.max(0);
            state.sel_set = true;
            let state = state.clone();
            let _ = host.post_ui(move |env, host| {
                if let Some(view) = host.view_ref(handle) {
                    apply_selection_values(env, &view, state.sel_mode, state.sel_start, state.sel_end);
                    let _ = host;
                }
                Ok(())
            });
            true
        }
        (PropKind::Checked, PropValue::Bool(checked))
            if matches!(kind, KIND_CHECK_BOX | KIND_RADIO_BUTTON) =>
        {
            if let Some(state) = backend.widget_states.get_mut(&id) {
                state.checked = *checked;
            }
            let checked = *checked;
            let _ = host.post_ui(move |env, host| {
                if let Some(view) = host.view_ref(handle) {
                    api::call_void(
                        env,
                        &view,
                        "android/widget/CompoundButton",
                        "setChecked",
                        "(Z)V",
                        &[JValue::Bool(bool_arg(checked))],
                    )?;
                }
                Ok(())
            });
            true
        }
        (PropKind::Options, PropValue::Options(options)) => match kind {
            KIND_COMBO_BOX => {
                let Some(state) = backend.widget_states.get_mut(&id) else {
                    return false;
                };
                state.options = options.clone();
                let mut chosen = -1i32;
                if !state.combo_desired_text.is_empty() {
                    if let Some(pos) = state
                        .options
                        .iter()
                        .position(|option| *option == state.combo_desired_text)
                    {
                        chosen = pos as i32;
                    }
                }
                if chosen < 0 && !state.options.is_empty() {
                    chosen = 0;
                }
                state.combo_selection = chosen;
                state.combo_desired_text = if chosen >= 0 {
                    state.options[chosen as usize].clone()
                } else {
                    String::new()
                };
                let state = state.clone();
                let _ = host.post_ui(move |env, _host| {
                    if let (Some(adapter), Some(spinner)) = (&state.combo_adapter, &state.combo_spinner) {
                        populate_combo_values(env, adapter, Some(spinner), &state.options, chosen);
                    }
                    Ok(())
                });
                true
            }
            KIND_LIST_BOX => {
                let Some(state) = backend.widget_states.get_mut(&id) else {
                    return false;
                };
                state.options = options.clone();
                let state = state.clone();
                let _ = host.post_ui(move |env, _host| {
                    if let Some(adapter) = &state.list_adapter {
                        apply_list_options_values(
                            env,
                            adapter,
                            state.list_view.as_ref(),
                            &state.options,
                            &state.list_selection,
                        );
                    }
                    Ok(())
                });
                true
            }
            _ => false,
        },
        (PropKind::Selection, PropValue::Selection(indices)) => match kind {
            KIND_COMBO_BOX => {
                let Some(state) = backend.widget_states.get_mut(&id) else {
                    return false;
                };
                if let Some(&index) = indices.first() {
                    let index = index.min(i32::MAX as usize) as i32;
                    if index >= 0 && (index as usize) < state.options.len() {
                        state.combo_selection = index;
                        state.combo_desired_text = state.options[index as usize].clone();
                        let spinner = state.combo_spinner.clone();
                        let _ = host.post_ui(move |env, _host| {
                            if let Some(spinner) = spinner {
                                api::call_void(
                                    env,
                                    &spinner,
                                    "android/widget/AdapterView",
                                    "setSelection",
                                    "(I)V",
                                    &[JValue::Int(index)],
                                )?;
                            }
                            Ok(())
                        });
                    }
                }
                true
            }
            KIND_LIST_BOX => {
                let Some(state) = backend.widget_states.get_mut(&id) else {
                    return false;
                };
                state.list_selection = indices.clone();
                let state = state.clone();
                let _ = host.post_ui(move |env, _host| {
                    if let Some(list) = &state.list_view {
                        apply_list_selection_values(env, list, state.options.len(), &state.list_selection);
                    }
                    Ok(())
                });
                true
            }
            _ => false,
        },
        (PropKind::Min | PropKind::Max | PropKind::Value, value)
            if matches!(kind, KIND_SLIDER | KIND_SPIN_BOX | KIND_DOUBLE_SPIN_BOX) =>
        {
            let Some(number) = support::prop_number(value) else {
                return false;
            };
            let Some(state) = backend.widget_states.get_mut(&id) else {
                return false;
            };
            match kind {
                KIND_SLIDER => {
                    let rounded = number.round() as i64;
                    match prop {
                        PropKind::Min => state.slider_min = rounded,
                        PropKind::Max => state.slider_max = rounded.max(state.slider_min),
                        PropKind::Value => {
                            state.slider_value = rounded.clamp(state.slider_min, state.slider_max)
                        }
                        _ => {}
                    }
                    if state.slider_max < state.slider_min {
                        state.slider_max = state.slider_min;
                    }
                    state.slider_value = state.slider_value.clamp(state.slider_min, state.slider_max);
                    let state = state.clone();
                    let _ = host.post_ui(move |env, _host| {
                        if let Some(seek) = &state.seek_bar {
                            let span = (state.slider_max - state.slider_min)
                                .clamp(0, i32::MAX as i64) as i32;
                            let _ = api::call_void(
                                env,
                                seek,
                                "android/widget/ProgressBar",
                                "setMax",
                                "(I)V",
                                &[JValue::Int(span)],
                            );
                            let progress = (state.slider_value - state.slider_min)
                                .clamp(0, span as i64) as i32;
                            let _ = api::call_void(
                                env,
                                seek,
                                "android/widget/ProgressBar",
                                "setProgress",
                                "(I)V",
                                &[JValue::Int(progress)],
                            );
                        }
                        Ok(())
                    });
                }
                KIND_SPIN_BOX => {
                    let rounded = number.round() as i64;
                    match prop {
                        PropKind::Min => state.spin_min = rounded,
                        PropKind::Max => state.spin_max = rounded,
                        PropKind::Value => state.spin_value = rounded,
                        _ => {}
                    }
                    let low = state.spin_min.min(state.spin_max);
                    let high = state.spin_min.max(state.spin_max);
                    state.spin_value = state.spin_value.clamp(low, high);
                    let field = state.spin_field.clone();
                    let text = state.spin_value.to_string();
                    let _ = host.post_ui(move |env, _host| {
                        show_spin_values(env, field.as_ref(), &text);
                        Ok(())
                    });
                }
                KIND_DOUBLE_SPIN_BOX => {
                    match prop {
                        PropKind::Min => state.dspin_min = number,
                        PropKind::Max => state.dspin_max = number,
                        PropKind::Value => state.dspin_value = number,
                        _ => {}
                    }
                    let low = state.dspin_min.min(state.dspin_max);
                    let high = state.dspin_min.max(state.dspin_max);
                    if state.dspin_value.is_finite() {
                        state.dspin_value = state.dspin_value.clamp(low, high);
                    }
                    let field = state.dspin_field.clone();
                    let text = format_double(state.dspin_value, state.dspin_decimals);
                    let _ = host.post_ui(move |env, _host| {
                        show_spin_values(env, field.as_ref(), &text);
                        Ok(())
                    });
                }
                _ => {}
            }
            true
        }
        (PropKind::Min | PropKind::Max, value) if kind == KIND_PROGRESS_BAR => {
            let Some(number) = support::prop_number(value) else {
                return false;
            };
            if let Some(state) = backend.widget_states.get_mut(&id) {
                match prop {
                    PropKind::Min => state.progress_min = number.round() as i64,
                    PropKind::Max => state.progress_max = number.round() as i64,
                    _ => {}
                }
                let low = state.progress_min;
                let high = state.progress_max.max(low);
                state.progress_max = high;
                if !state.progress_value.is_finite() {
                    state.progress_value = low as f64;
                }
                state.progress_value = state.progress_value.clamp(low as f64, high as f64);
                let state = state.clone();
                let _ = host.post_ui(move |env, _host| {
                    apply_progress_values_ui(env, &state);
                    Ok(())
                });
            }
            true
        }
        (PropKind::Progress, value) if kind == KIND_PROGRESS_BAR => {
            let Some(number) = support::prop_number(value) else {
                return false;
            };
            if let Some(state) = backend.widget_states.get_mut(&id) {
                state.progress_value = number;
                let low = state.progress_min;
                let high = state.progress_max.max(low);
                state.progress_max = high;
                if state.progress_value.is_finite() {
                    state.progress_value = state.progress_value.clamp(low as f64, high as f64);
                }
                let state = state.clone();
                let _ = host.post_ui(move |env, _host| {
                    apply_progress_values_ui(env, &state);
                    Ok(())
                });
            }
            true
        }
        (PropKind::TextVisible, PropValue::Bool(visible)) if kind == KIND_PROGRESS_BAR => {
            if let Some(state) = backend.widget_states.get_mut(&id) {
                state.progress_text_visible = *visible;
            }
            let label = backend
                .widget_states
                .get(&id)
                .and_then(|state| state.progress_label.clone());
            let visible = *visible;
            let _ = host.post_ui(move |env, _host| {
                if let Some(label) = label {
                    api::set_visibility(
                        env,
                        &label,
                        if visible {
                            api::VIEW_VISIBLE
                        } else {
                            api::VIEW_GONE
                        },
                    )?;
                }
                Ok(())
            });
            true
        }
        (PropKind::Decimals, PropValue::Int(decimals)) if kind == KIND_DOUBLE_SPIN_BOX => {
            let Some(state) = backend.widget_states.get_mut(&id) else {
                return false;
            };
            state.dspin_decimals = (*decimals).clamp(0, 20) as i32;
            let field = state.dspin_field.clone();
            let text = format_double(state.dspin_value, state.dspin_decimals);
            let _ = host.post_ui(move |env, _host| {
                show_spin_values(env, field.as_ref(), &text);
                Ok(())
            });
            true
        }
        (PropKind::Flat, PropValue::Bool(flat)) if kind == KIND_BUTTON => {
            let Some(state) = backend.widget_states.get_mut(&id) else {
                return false;
            };
            state.flat = *flat;
            let default_bg = state.default_background.clone();
            let flat = *flat;
            let _ = host.post_ui(move |env, host| {
                if let Some(view) = host.view_ref(handle) {
                    if flat {
                        api::set_background_drawable(env, &view, None)?;
                    } else if let Some(bg) = default_bg {
                        let resources = get_resources(env, host)?;
                        if let Some(cloned) =
                            api::clone_drawable_with_resources(env, bg.as_obj(), &resources)?
                        {
                            api::set_background_drawable(env, &view, Some(&cloned))?;
                        }
                    }
                }
                Ok(())
            });
            true
        }
        (PropKind::Down, PropValue::Bool(down)) if kind == KIND_BUTTON => {
            let down = *down;
            let _ = host.post_ui(move |env, host| {
                if let Some(view) = host.view_ref(handle) {
                    api::call_void(
                        env,
                        &view,
                        "android/view/View",
                        "setAlpha",
                        "(F)V",
                        &[JValue::Float(if down { 0.65 } else { 1.0 })],
                    )?;
                    api::call_void(
                        env,
                        &view,
                        "android/view/View",
                        "setPressed",
                        "(Z)V",
                        &[JValue::Bool(bool_arg(down))],
                    )?;
                }
                Ok(())
            });
            true
        }
        (PropKind::Default, PropValue::Bool(_)) if kind == KIND_BUTTON => true,
        (PropKind::Href, PropValue::Text(_)) if kind == KIND_HYPERLINK => true,
        (PropKind::Min | PropKind::Max, _) if matches!(kind, KIND_DATE_PICKER | KIND_TIME_PICKER) => true,
        (PropKind::Icon, PropValue::Text(name)) if kind == KIND_IMAGE => {
            let bytes = crate::icon::icon_bytes(name)
                .map(|bytes| bytes.to_vec())
                .unwrap_or_default();
            let Some(state) = backend.widget_states.get_mut(&id) else {
                return false;
            };
            state.image_bytes = bytes;
            let state = state.clone();
            let _ = host.post_ui(move |env, host| {
                apply_image_values(
                    env,
                    host,
                    state.image_view.as_ref(),
                    state.image_fallback.as_ref(),
                    &state.image_bytes,
                    &state.image_source,
                    state.icon_size_dp,
                );
                Ok(())
            });
            true
        }
        (PropKind::Icon, PropValue::Text(name))
            if matches!(
                kind,
                KIND_BUTTON | KIND_TEXT_FIELD | KIND_CHECK_BOX | KIND_RADIO_BUTTON
            ) =>
        {
            let bytes = crate::icon::icon_bytes(name)
                .map(|bytes| bytes.to_vec())
                .unwrap_or_default();
            if let Some(state) = backend.widget_states.get_mut(&id) {
                state.icon_bytes = bytes;
            }
            let state = backend.widget_states.get(&id).cloned();
            if let Some(state) = state {
                let _ = host.post_ui(move |env, host| {
                    if kind == KIND_TEXT_FIELD {
                        if let Some(view) = state.spin_field.as_ref().or(state.image_view.as_ref()) {
                            let _ = view;
                        }
                        if let Some(view) = host.view_ref(handle) {
                            set_compound_icon(env, host, &view, &state.icon_bytes, state.icon_size_dp, kind)?;
                        }
                    } else if let Some(view) = host.view_ref(handle) {
                        set_compound_icon(env, host, &view, &state.icon_bytes, state.icon_size_dp, kind)?;
                    }
                    Ok(())
                });
            }
            true
        }
        (PropKind::LeadingIcon, PropValue::Text(name))
            if matches!(kind, KIND_TEXT_FIELD | KIND_TEXT_AREA) =>
        {
            let bytes = crate::icon::icon_bytes(name)
                .map(|bytes| bytes.to_vec())
                .unwrap_or_default();
            if let Some(state) = backend.widget_states.get_mut(&id) {
                state.icon_bytes = bytes;
            }
            let state = backend.widget_states.get(&id).cloned();
            if let Some(state) = state {
                let _ = host.post_ui(move |env, host| {
                    if let Some(view) = host.view_ref(handle) {
                        set_compound_icon(env, host, &view, &state.icon_bytes, state.icon_size_dp, kind)?;
                    }
                    Ok(())
                });
            }
            true
        }
        (PropKind::IconSize, PropValue::Int(size))
            if matches!(
                kind,
                KIND_IMAGE
                    | KIND_BUTTON
                    | KIND_TEXT_FIELD
                    | KIND_CHECK_BOX
                    | KIND_RADIO_BUTTON
            ) =>
        {
            let size = (*size).clamp(0, i32::MAX as i64) as i32;
            if let Some(state) = backend.widget_states.get_mut(&id) {
                state.icon_size_dp = size;
            }
            let state = backend.widget_states.get(&id).cloned();
            if let Some(state) = state {
                let _ = host.post_ui(move |env, host| {
                    if kind == KIND_IMAGE {
                        apply_image_values(
                            env,
                            host,
                            state.image_view.as_ref(),
                            state.image_fallback.as_ref(),
                            &state.image_bytes,
                            &state.image_source,
                            state.icon_size_dp,
                        );
                    } else if let Some(view) = host.view_ref(handle) {
                        set_compound_icon(env, host, &view, &state.icon_bytes, state.icon_size_dp, kind)?;
                    }
                    Ok(())
                });
            }
            true
        }
        (PropKind::FgColor, PropValue::Color(color)) => {
            apply_fg_color(backend, id, handle, kind, *color)
        }
        (PropKind::BgColor, PropValue::Color(color)) => {
            apply_bg_color(backend, id, handle, kind, *color)
        }
        (PropKind::Align, PropValue::Text(align))
            if matches!(
                kind,
                KIND_BUTTON
                    | KIND_TEXT
                    | KIND_TEXT_FIELD
                    | KIND_TEXT_AREA
                    | KIND_RICH_TEXT_AREA
                    | KIND_CHECK_BOX
                    | KIND_RADIO_BUTTON
                    | KIND_HYPERLINK
                    | KIND_DATE_PICKER
                    | KIND_TIME_PICKER
                    | KIND_IMAGE
            ) =>
        {
            apply_align(backend, id, handle, kind, align)
        }
        _ => false,
    };
    result
}

fn apply_progress_values_ui(env: &mut JNIEnv, state: &State) {
    let Some(bar) = &state.progress_bar else {
        return;
    };
    let low = state.progress_min;
    let high = state.progress_max.max(low);
    let value = if state.progress_value.is_finite() {
        state.progress_value.clamp(low as f64, high as f64)
    } else {
        low as f64
    };
    let range = (high - low).max(1) as f64;
    let fraction = (value - low as f64) / range;
    let progress = (fraction * 1000.0).round() as i32;
    let _ = api::call_void(env, bar, "android/widget/ProgressBar", "setMax", "(I)V", &[JValue::Int(1000)]);
    let _ = api::call_void(
        env,
        bar,
        "android/widget/ProgressBar",
        "setProgress",
        "(I)V",
        &[JValue::Int(progress.clamp(0, 1000))],
    );
    if let Some(label) = &state.progress_label {
        let percent = (fraction * 100.0).round() as i64;
        let _ = api::set_text(env, label, &format!("{percent}%"));
    }
}

fn apply_fg_color(
    backend: &mut AndroidBackend,
    id: EltId,
    handle: u64,
    kind: i32,
    color: Color,
) -> bool {
    let Some(host) = backend.host.clone() else {
        return false;
    };
    let Some(state) = backend.widget_states.get(&id).cloned() else {
        return false;
    };
    let inherit = matches!(color, Color::Inherit);
    let rgb = if inherit {
        0
    } else {
        let (r, g, b, _) = support::split_color(color);
        api::argb_rgb(r, g, b)
    };
    let theme = host.android_theme.clone();
    let default_color = state.default_text_color;
    match kind {
        KIND_SPIN_BOX | KIND_DOUBLE_SPIN_BOX => {
            let (field, plus, minus, default_field, default_button) = if kind == KIND_SPIN_BOX {
                (
                    state.spin_field.clone(),
                    state.spin_plus.clone(),
                    state.spin_minus.clone(),
                    state.spin_field_default_text_color,
                    state.spin_button_default_text_color,
                )
            } else {
                (
                    state.dspin_field.clone(),
                    state.dspin_plus.clone(),
                    state.dspin_minus.clone(),
                    state.dspin_field_default_text_color,
                    state.dspin_button_default_text_color,
                )
            };
            let field_color = if inherit { default_field } else { rgb };
            let button_color = if inherit { default_button } else { rgb };
            let _ = host.post_ui(move |env, _host| {
                if let Some(field) = field {
                    api::set_text_color(env, &field, field_color)?;
                }
                if let Some(plus) = plus {
                    api::set_text_color(env, &plus, button_color)?;
                }
                if let Some(minus) = minus {
                    api::set_text_color(env, &minus, button_color)?;
                }
                Ok(())
            });
            true
        }
        KIND_COMBO_BOX => {
            let color = if inherit { theme.foreground } else { rgb };
            let adapter = state.combo_adapter.clone();
            let _ = host.post_ui(move |env, _host| {
                if let Some(adapter) = adapter {
                    api::call_void(
                        env,
                        &adapter,
                        "dev/rsfusion/android/host/AndroidHost$ColorArrayAdapter",
                        "setItemTextColor",
                        "(I)V",
                        &[JValue::Int(color)],
                    )?;
                }
                Ok(())
            });
            true
        }
        KIND_LIST_BOX => {
            let color = if inherit { default_color } else { rgb };
            let adapter = state.list_adapter.clone();
            let _ = host.post_ui(move |env, _host| {
                if let Some(adapter) = adapter {
                    api::call_void(
                        env,
                        &adapter,
                        "dev/rsfusion/android/host/AndroidHost$ColorArrayAdapter",
                        "setItemTextColor",
                        "(I)V",
                        &[JValue::Int(color)],
                    )?;
                }
                Ok(())
            });
            true
        }
        KIND_PROGRESS_BAR => {
            let tint = if inherit { theme.accent } else { rgb };
            let label_color = if inherit { default_color } else { rgb };
            let bar = state.progress_bar.clone();
            let label = state.progress_label.clone();
            let _ = host.post_ui(move |env, _host| {
                if let Some(bar) = bar {
                    let csl = ret_object(call_static_method(
                        env,
                        "android/content/res/ColorStateList",
                        "valueOf",
                        "(I)Landroid/content/res/ColorStateList;",
                        &[JValue::Int(tint)],
                    )?)?;
                    api::call_void(
                        env,
                        &bar,
                        "android/widget/ProgressBar",
                        "setProgressTintList",
                        "(Landroid/content/res/ColorStateList;)V",
                        &[JValue::Object(&csl)],
                    )?;
                }
                if let Some(label) = label {
                    api::set_text_color(env, &label, label_color)?;
                }
                Ok(())
            });
            true
        }
        KIND_SLIDER => {
            let tint = if inherit { theme.accent } else { rgb };
            let seek = state.seek_bar.clone();
            let _ = host.post_ui(move |env, _host| {
                if let Some(seek) = seek {
                    let csl1 = ret_object(call_static_method(
                        env,
                        "android/content/res/ColorStateList",
                        "valueOf",
                        "(I)Landroid/content/res/ColorStateList;",
                        &[JValue::Int(tint)],
                    )?)?;
                    let csl2 = ret_object(call_static_method(
                        env,
                        "android/content/res/ColorStateList",
                        "valueOf",
                        "(I)Landroid/content/res/ColorStateList;",
                        &[JValue::Int(tint)],
                    )?)?;
                    let _ = api::call_void(
                        env,
                        &seek,
                        "android/widget/ProgressBar",
                        "setProgressTintList",
                        "(Landroid/content/res/ColorStateList;)V",
                        &[JValue::Object(&csl1)],
                    );
                    let _ = api::call_void(
                        env,
                        &seek,
                        "android/widget/AbsSeekBar",
                        "setThumbTintList",
                        "(Landroid/content/res/ColorStateList;)V",
                        &[JValue::Object(&csl2)],
                    );
                }
                Ok(())
            });
            true
        }
        KIND_H_LINE | KIND_V_LINE => {
            let line_color = if inherit { theme.border } else { rgb };
            let line = state.line_view.clone();
            let _ = host.post_ui(move |env, _host| {
                if let Some(line) = line {
                    api::set_background_color(env, &line, line_color)?;
                }
                Ok(())
            });
            true
        }
        KIND_IMAGE => {
            let color = if inherit { theme.foreground } else { rgb };
            let fallback = state.image_fallback.clone();
            let _ = host.post_ui(move |env, _host| {
                if let Some(fallback) = fallback {
                    api::set_text_color(env, &fallback, color)?;
                }
                Ok(())
            });
            true
        }
        KIND_DATE_PICKER | KIND_TIME_PICKER => {
            let color = if inherit {
                state.picker_button_default_text_color
            } else {
                rgb
            };
            let button = state.picker_button.clone();
            let _ = host.post_ui(move |env, _host| {
                if let Some(button) = button {
                    api::set_text_color(env, &button, color)?;
                }
                Ok(())
            });
            true
        }
        KIND_BUTTON
        | KIND_TEXT
        | KIND_TEXT_FIELD
        | KIND_TEXT_AREA
        | KIND_RICH_TEXT_AREA
        | KIND_CHECK_BOX
        | KIND_RADIO_BUTTON
        | KIND_HYPERLINK => {
            let color = if inherit { default_color } else { rgb };
            let _ = host.post_ui(move |env, host| {
                if let Some(view) = host.view_ref(handle) {
                    api::set_text_color(env, &view, color)?;
                }
                Ok(())
            });
            true
        }
        _ => false,
    }
}

fn apply_bg_color(
    backend: &mut AndroidBackend,
    id: EltId,
    handle: u64,
    kind: i32,
    color: Color,
) -> bool {
    let Some(host) = backend.host.clone() else {
        return false;
    };
    let Some(state) = backend.widget_states.get(&id).cloned() else {
        return false;
    };
    let inherit = matches!(color, Color::Inherit);
    let rgb = if inherit {
        0
    } else {
        let (r, g, b, _) = support::split_color(color);
        api::argb_rgb(r, g, b)
    };
    let theme = host.android_theme.clone();
    match kind {
        KIND_H_LINE | KIND_V_LINE => {
            let color = if inherit { theme.border } else { rgb };
            let line = state.line_view.clone();
            let _ = host.post_ui(move |env, _host| {
                if let Some(line) = line {
                    api::set_background_color(env, &line, color)?;
                }
                Ok(())
            });
            true
        }
        KIND_COMBO_BOX => {
            let fill = if inherit { theme.surface } else { rgb };
            let _ = host.post_ui(move |env, host| {
                if let Some(view) = host.view_ref(handle) {
                    let bg = combo_box_background(env, host, fill)?;
                    api::call_void(
                        env,
                        &view,
                        "android/view/View",
                        "setBackground",
                        "(Landroid/graphics/drawable/Drawable;)V",
                        &[JValue::Object(&bg)],
                    )?;
                }
                Ok(())
            });
            true
        }
        KIND_DATE_PICKER | KIND_TIME_PICKER => {
            let default_bg = state.picker_button_default_bg.clone();
            let button = state.picker_button.clone();
            let _ = host.post_ui(move |env, host| {
                if let Some(button) = button {
                    if inherit {
                        if let Some(bg) = default_bg {
                            let resources = get_resources(env, host)?;
                            if let Some(cloned) =
                                api::clone_drawable_with_resources(env, bg.as_obj(), &resources)?
                            {
                                api::set_background_drawable(env, &button, Some(&cloned))?;
                            }
                        } else {
                            api::set_background_drawable(env, &button, None)?;
                        }
                    } else {
                        api::set_background_color(env, &button, rgb)?;
                    }
                }
                Ok(())
            });
            true
        }
        KIND_SPIN_BOX | KIND_DOUBLE_SPIN_BOX => {
            let field = if kind == KIND_SPIN_BOX {
                state.spin_field.clone()
            } else {
                state.dspin_field.clone()
            };
            let field_bg = if kind == KIND_SPIN_BOX {
                state.spin_field_default_bg.clone()
            } else {
                state.dspin_field_default_bg.clone()
            };
            let default_bg = state.default_background.clone();
            let _ = host.post_ui(move |env, host| {
                if let Some(view) = host.view_ref(handle) {
                    if inherit {
                        let resources = get_resources(env, host)?;
                        if let Some(bg) = default_bg {
                            if let Some(cloned) =
                                api::clone_drawable_with_resources(env, bg.as_obj(), &resources)?
                            {
                                api::set_background_drawable(env, &view, Some(&cloned))?;
                            }
                        } else {
                            api::set_background_drawable(env, &view, None)?;
                        }
                        if let Some(field) = field {
                            if let Some(bg) = field_bg {
                                if let Some(cloned) =
                                    api::clone_drawable_with_resources(env, bg.as_obj(), &resources)?
                                {
                                    api::set_background_drawable(env, &field, Some(&cloned))?;
                                }
                            } else {
                                api::set_background_drawable(env, &field, None)?;
                            }
                        }
                    } else {
                        api::set_background_color(env, &view, rgb)?;
                        if let Some(field) = field {
                            api::set_background_color(env, &field, rgb)?;
                        }
                    }
                }
                Ok(())
            });
            true
        }
        _ => {
            let default_bg = state.default_background.clone();
            let _ = host.post_ui(move |env, host| {
                if let Some(view) = host.view_ref(handle) {
                    if inherit {
                        let resources = get_resources(env, host)?;
                        if let Some(bg) = default_bg {
                            if let Some(cloned) =
                                api::clone_drawable_with_resources(env, bg.as_obj(), &resources)?
                            {
                                api::set_background_drawable(env, &view, Some(&cloned))?;
                            }
                        } else {
                            api::set_background_drawable(env, &view, None)?;
                        }
                    } else {
                        api::set_background_color(env, &view, rgb)?;
                    }
                }
                Ok(())
            });
            true
        }
    }
}

fn apply_align(
    backend: &mut AndroidBackend,
    id: EltId,
    handle: u64,
    kind: i32,
    align: &str,
) -> bool {
    let Some(host) = backend.host.clone() else {
        return false;
    };
    let Some(state) = backend.widget_states.get(&id).cloned() else {
        return false;
    };
    let value = align.trim().to_ascii_lowercase();
    let horizontal = if value == "center" || value == "centre" {
        "CENTER_HORIZONTAL"
    } else if value == "right" || value == "end" {
        "END"
    } else {
        "START"
    };
    let is_multiline = matches!(kind, KIND_TEXT_AREA | KIND_RICH_TEXT_AREA);
    let image_fallback = state.image_fallback.clone();
    let picker_button = state.picker_button.clone();
    let _ = host.post_ui(move |env, host| {
        let horizontal_value = gravity_name_value(env, horizontal);
        let vertical = if is_multiline {
            api::gravity(env, "TOP")
        } else {
            api::gravity(env, "CENTER_VERTICAL")
        };
        if matches!(
            kind,
            KIND_BUTTON
                | KIND_TEXT
                | KIND_TEXT_FIELD
                | KIND_TEXT_AREA
                | KIND_RICH_TEXT_AREA
                | KIND_CHECK_BOX
                | KIND_RADIO_BUTTON
                | KIND_HYPERLINK
        ) {
            if let Some(view) = host.view_ref(handle) {
                api::set_gravity(env, &view, "android/widget/TextView", horizontal_value | vertical)?;
            }
        } else if kind == KIND_IMAGE {
            if let Some(fallback) = image_fallback {
                let top = api::gravity(env, "TOP");
                api::set_gravity(env, &fallback, "android/widget/TextView", horizontal_value | top)?;
            }
        } else if matches!(kind, KIND_DATE_PICKER | KIND_TIME_PICKER) {
            if let Some(button) = picker_button {
                let center_v = api::gravity(env, "CENTER_VERTICAL");
                api::set_gravity(env, &button, "android/widget/TextView", horizontal_value | center_v)?;
            }
        }
        Ok(())
    });
    true
}

pub(in crate::ports::android) fn apply(
    backend: &mut AndroidBackend,
    id: EltId,
    handle: u64,
    kind: i32,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    native_apply(backend, id, handle, kind, prop, value)
}

// ---- Core-side native event handling --------------------------------------

pub(in crate::ports::android) fn handle_spin_nudge(
    backend: &mut AndroidBackend,
    id: EltId,
    handle: u64,
    delta: i32,
) -> Option<NativeEvent> {
    let host = backend.host.clone()?;
    let kind = backend.kinds.get(&id).copied()?;
    let is_double = matches!(kind, crate::tree::WidgetKind::DoubleSpinBox);
    let state = backend.widget_states.get(&id)?.clone();
    if is_double {
        let field = state.dspin_field.clone()?;
        let parsed = host
            .call_ui({
                let field = field.clone();
                move |env, _host| Ok(parse_double_text(&api::get_text(env, &field)))
            })
            .ok()
            .flatten();
        let base = parsed.unwrap_or(state.dspin_value);
        let low = state.dspin_min.min(state.dspin_max);
        let high = state.dspin_min.max(state.dspin_max);
        let value = (base + delta as f64).clamp(low, high);
        let changed = value != state.dspin_value;
        if let Some(state) = backend.widget_states.get_mut(&id) {
            state.dspin_value = value;
        }
        let field = state.dspin_field.clone();
        let text = format_double(value, state.dspin_decimals);
        let _ = host.post_ui(move |env, _host| {
            show_spin_values(env, field.as_ref(), &text);
            Ok(())
        });
        if changed {
            Some(NativeEvent::ValueChangedFloat(handle, value))
        } else {
            None
        }
    } else {
        let field = state.spin_field.clone()?;
        let parsed = host
            .call_ui({
                let field = field.clone();
                move |env, _host| Ok(parse_int_text(&api::get_text(env, &field)))
            })
            .ok()
            .flatten();
        let base = parsed.unwrap_or(state.spin_value);
        let low = state.spin_min.min(state.spin_max);
        let high = state.spin_min.max(state.spin_max);
        let value = (base + delta as i64).clamp(low, high);
        let changed = value != state.spin_value;
        if let Some(state) = backend.widget_states.get_mut(&id) {
            state.spin_value = value;
        }
        let field = state.spin_field.clone();
        let text = value.to_string();
        let _ = host.post_ui(move |env, _host| {
            show_spin_values(env, field.as_ref(), &text);
            Ok(())
        });
        if changed {
            Some(NativeEvent::ValueChanged(handle, value))
        } else {
            None
        }
    }
}

pub(in crate::ports::android) fn commit_spin_field(
    backend: &mut AndroidBackend,
    id: EltId,
    handle: u64,
    finish: bool,
) -> Option<NativeEvent> {
    let host = backend.host.clone()?;
    let kind = backend.kinds.get(&id).copied()?;
    let is_double = matches!(kind, crate::tree::WidgetKind::DoubleSpinBox);
    let state = backend.widget_states.get(&id)?.clone();
    if is_double {
        let field = state.dspin_field.clone()?;
        let text = host
            .call_ui({
                let field = field.clone();
                move |env, _host| Ok(api::get_text(env, &field))
            })
            .ok()?;
        if let Some(parsed) = parse_double_text(&text) {
            let low = state.dspin_min.min(state.dspin_max);
            let high = state.dspin_min.max(state.dspin_max);
            let value = parsed.clamp(low, high);
            let changed = value != state.dspin_value;
            if let Some(state) = backend.widget_states.get_mut(&id) {
                state.dspin_value = value;
            }
            let text = format_double(value, state.dspin_decimals);
            let field = state.dspin_field.clone();
            let _ = host.post_ui(move |env, host| {
                show_spin_values(env, field.as_ref(), &text);
                if finish {
                    bridge::clear_focus_now(env, host, handle);
                }
                Ok(())
            });
            if changed {
                return Some(NativeEvent::ValueChangedFloat(handle, value));
            }
        } else {
            let text = format_double(state.dspin_value, state.dspin_decimals);
            let field = state.dspin_field.clone();
            let _ = host.post_ui(move |env, _host| {
                show_spin_values(env, field.as_ref(), &text);
                Ok(())
            });
        }
    } else {
        let field = state.spin_field.clone()?;
        let text = host
            .call_ui({
                let field = field.clone();
                move |env, _host| Ok(api::get_text(env, &field))
            })
            .ok()?;
        if let Some(parsed) = parse_int_text(&text) {
            let low = state.spin_min.min(state.spin_max);
            let high = state.spin_min.max(state.spin_max);
            let value = parsed.clamp(low, high);
            let changed = value != state.spin_value;
            if let Some(state) = backend.widget_states.get_mut(&id) {
                state.spin_value = value;
            }
            let text = value.to_string();
            let field = state.spin_field.clone();
            let _ = host.post_ui(move |env, host| {
                show_spin_values(env, field.as_ref(), &text);
                if finish {
                    bridge::clear_focus_now(env, host, handle);
                }
                Ok(())
            });
            if changed {
                return Some(NativeEvent::ValueChanged(handle, value));
            }
        } else {
            let text = state.spin_value.to_string();
            let field = state.spin_field.clone();
            let _ = host.post_ui(move |env, _host| {
                show_spin_values(env, field.as_ref(), &text);
                Ok(())
            });
        }
    }
    None
}

pub(in crate::ports::android) fn open_picker_dialog(
    backend: &mut AndroidBackend,
    id: EltId,
    handle: u64,
) {
    let Some(host) = backend.host.clone() else {
        return;
    };
    if host.shared.is_quit_requested() {
        return;
    }
    let Some(state) = backend.widget_states.get(&id).cloned() else {
        return;
    };
    let kind = match backend.kinds.get(&id).copied() {
        Some(crate::tree::WidgetKind::DatePicker) => KIND_DATE_PICKER,
        Some(crate::tree::WidgetKind::TimePicker) => KIND_TIME_PICKER,
        _ => return,
    };
    if let Some(old_dialog) = state.picker_dialog.clone() {
        let showing = host
            .call_ui(move |env, _host| {
                Ok(api::call_bool(
                    env,
                    &old_dialog,
                    "android/app/Dialog",
                    "isShowing",
                    "()Z",
                    &[],
                )
                .unwrap_or(false))
            })
            .unwrap_or(false);
        if showing {
            return;
        }
    }
    for callback_id in &state.callback_ids {
        host.unregister_callback(*callback_id);
        host.ui_state
            .active_dialogs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(callback_id);
    }
    if let Some(state) = backend.widget_states.get_mut(&id) {
        state.callback_ids.clear();
        state.picker_dialog = None;
    }
    let button = state.picker_button.clone();
    let is_date = kind == KIND_DATE_PICKER;
    let second = state.time_second;
    let date_state = (state.date_year, state.date_month, state.date_day);
    let time_state = (state.time_hour, state.time_minute, state.time_second);
    let set_callback_id = host.register_callback(move |env, host, int_arg, long_arg, double_arg, _text| {
        if host.shared.is_quit_requested() {
            return;
        }
        let activity = host.activity.as_obj();
        if api::call_bool(env, activity, "android/app/Activity", "isFinishing", "()Z", &[])
            .unwrap_or(false)
            || api::call_bool(env, activity, "android/app/Activity", "isDestroyed", "()Z", &[])
                .unwrap_or(false)
        {
            return;
        }
        let formatted = if is_date {
            let year = int_arg;
            let month = long_arg as i32 + 1;
            let day = double_arg as i32;
            format_date(year, month, day)
        } else {
            let hour = int_arg;
            let minute = long_arg as i32;
            format_time(hour, minute, second)
        };
        let current = button
            .as_ref()
            .map(|b| api::get_text(env, b))
            .unwrap_or_default();
        if let Some(button) = &button {
            let _ = api::set_text(env, button, &formatted);
        }
        if current != formatted {
            host.shared
                .push_event(NativeEvent::TextChanged(handle, formatted));
        }
    });
    let dismiss_callback_id = host.register_callback(move |_env, host, _i, _l, _d, _t| {
        host.ui_state
            .active_dialogs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&set_callback_id);
    });
    if let Some(state) = backend.widget_states.get_mut(&id) {
        state.callback_ids.push(set_callback_id);
        state.callback_ids.push(dismiss_callback_id);
    }
    let created = host.call_ui(move |env, host| -> Result<Option<GlobalRef>, String> {
        if host.shared.is_quit_requested() {
            return Ok(None);
        }
        let activity = host.activity.as_obj();
        if api::call_bool(env, activity, "android/app/Activity", "isFinishing", "()Z", &[])
            .unwrap_or(false)
            || api::call_bool(env, activity, "android/app/Activity", "isDestroyed", "()Z", &[])
                .unwrap_or(false)
        {
            return Ok(None);
        }
        let listener = if is_date {
            api::listener_date_set(env, host, set_callback_id)?
        } else {
            api::listener_time_set(env, host, set_callback_id)?
        };
        let dialog = if is_date {
            let month_zero = date_state.1.saturating_sub(1);
            new_object(
                env,
                "android/app/DatePickerDialog",
                "(Landroid/content/Context;Landroid/app/DatePickerDialog$OnDateSetListener;III)V",
                &[
                    JValue::Object(host.activity.as_obj()),
                    JValue::Object(&listener),
                    JValue::Int(date_state.0),
                    JValue::Int(month_zero),
                    JValue::Int(date_state.2),
                ],
            )?
        } else {
            new_object(
                env,
                "android/app/TimePickerDialog",
                "(Landroid/content/Context;Landroid/app/TimePickerDialog$OnTimeSetListener;IIZ)V",
                &[
                    JValue::Object(host.activity.as_obj()),
                    JValue::Object(&listener),
                    JValue::Int(time_state.0),
                    JValue::Int(time_state.1),
                    JValue::Bool(1),
                ],
            )?
        };
        let dismiss_listener = api::listener_dialog_dismiss(env, host, dismiss_callback_id)?;
        api::call_void(
            env,
            &dialog,
            "android/app/Dialog",
            "setOnDismissListener",
            "(Landroid/content/DialogInterface$OnDismissListener;)V",
            &[JValue::Object(&dismiss_listener)],
        )?;
        if api::call_void(env, &dialog, "android/app/Dialog", "show", "()V", &[]).is_err() {
            return Ok(None);
        }
        let showing = api::call_bool(env, &dialog, "android/app/Dialog", "isShowing", "()Z", &[])
            .unwrap_or(false);
        if !showing {
            return Ok(None);
        }
        let global = global_ref(env, &dialog)?;
        host.ui_state
            .active_dialogs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(set_callback_id, global.clone());
        Ok(Some(global))
    });
    match created {
        Ok(Some(dialog)) => {
            if let Some(state) = backend.widget_states.get_mut(&id) {
                state.picker_dialog = Some(dialog);
            }
        }
        Ok(None) => {
            host.unregister_callback(set_callback_id);
            host.unregister_callback(dismiss_callback_id);
            host.ui_state
                .active_dialogs
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&set_callback_id);
            if let Some(state) = backend.widget_states.get_mut(&id) {
                state.callback_ids.retain(|&cb| cb != set_callback_id && cb != dismiss_callback_id);
            }
        }
        Err(err) => {
            support::log_error(&format!("picker dialog creation failed: {err}"));
            host.unregister_callback(set_callback_id);
            host.unregister_callback(dismiss_callback_id);
            host.ui_state
                .active_dialogs
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&set_callback_id);
            if let Some(state) = backend.widget_states.get_mut(&id) {
                state.callback_ids.retain(|&cb| cb != set_callback_id && cb != dismiss_callback_id);
            }
        }
    }
}

pub(in crate::ports::android) fn destroy(
    backend: &mut AndroidBackend,
    id: EltId,
) {
    let Some(host) = backend.host.clone() else {
        return;
    };
    let Some(state) = backend.widget_states.remove(&id) else {
        return;
    };
    if let Some(handle) = backend.id_to_handle.get(&id).copied() {
        bridge::remove_focus_target(&host, handle);
        host.ui_state
            .rich_edits
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&handle);
    }
    for callback_id in &state.callback_ids {
        host.unregister_callback(*callback_id);
        host.ui_state
            .active_dialogs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(callback_id);
    }
    if let Some(dialog) = state.picker_dialog {
        let _ = host.call_ui(move |env, _host| {
            let _ = api::call_void(env, &dialog, "android/app/Dialog", "dismiss", "()V", &[]);
            Ok(())
        });
    }
}
