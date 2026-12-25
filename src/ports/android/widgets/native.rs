//! Native Android framework widget creation, property application and internal
//! event handling implemented in Rust via cached JNI framework calls.

use super::super::android_api as api;
use super::super::bridge::{self, HostRuntime, NativeEvent};
use super::super::jni_support::*;
use super::super::runtime::RichEditState;
use super::super::support::{self, guard_if, guard_some, guard_some_ret, if_ok, if_some, when};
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


fn gravity_name_value(env: &mut JNIEnv, value: &str) -> i32 {
    match value {
        "CENTER_HORIZONTAL" => api::gravity(env, "CENTER_HORIZONTAL"), "END" => GRAVITY_END,
        "CENTER" => api::gravity(env, "CENTER"), "TOP" => api::gravity(env, "TOP"),
        "CENTER_VERTICAL" => api::gravity(env, "CENTER_VERTICAL"), _ => api::gravity(env, "START"),
    }
}





fn set_on_click(env: &mut JNIEnv, view: &JObject<'_>, listener: &JObject<'_>) -> Result<(), String> {
    api::j_void!(env, view, "android/view/View", "setOnClickListener", "(Landroid/view/View$OnClickListener;)V",
        &[JValue::Object(listener)])
}

fn set_on_focus(env: &mut JNIEnv, view: &JObject<'_>, listener: &JObject<'_>) -> Result<(), String> {
    api::j_void!(env, view, "android/view/View", "setOnFocusChangeListener", "(Landroid/view/View$OnFocusChangeListener;)V",
        &[JValue::Object(listener)])
}

fn set_text_watcher(env: &mut JNIEnv, view: &JObject<'_>, watcher: &JObject<'_>) -> Result<(), String> {
    api::j_void!(env, view, "android/widget/TextView", "addTextChangedListener", "(Landroid/text/TextWatcher;)V",
        &[JValue::Object(watcher)])
}

fn attach_focus(env: &mut JNIEnv, host: &HostRuntime, handle: u64, view: &JObject<'_>) -> Result<(), String> {
    let focus = api::listener_focus(env, host, handle)?;
    set_on_focus(env, view, &focus)
}

fn attach_click(env: &mut JNIEnv, host: &HostRuntime, handle: u64, view: &JObject<'_>) -> Result<(), String> {
    let listener = api::listener_click(env, host, handle)?;
    set_on_click(env, view, &listener)
}

fn attach_click_focus(env: &mut JNIEnv, host: &HostRuntime, handle: u64, view: &JObject<'_>) -> Result<(), String> {
    attach_click(env, host, handle, view)?;
    attach_focus(env, host, handle, view)
}

fn get_resources<'local>(env: &mut JNIEnv<'local>, host: &HostRuntime) -> Result<JObject<'local>, String> {
    api::j_obj!(env, host.activity.as_obj(), "android/content/ContextWrapper", "getResources", "()Landroid/content/res/Resources;",
        &[])
}

fn clone_default_bg(env: &mut JNIEnv, host: &HostRuntime, view: &JObject<'_>) -> Option<GlobalRef> {
    let drawable = api::j_obj!(env, view, "android/view/View", "getBackground", "()Landroid/graphics/drawable/Drawable;",
        &[]).ok()?;
    guard_if!(drawable.is_null(), None);
    let resources = get_resources(env, host).ok()?;
    let cloned = api::clone_drawable_with_resources(env, &drawable, &resources).ok().flatten()?;
    env.new_global_ref(&cloned).ok()
}

fn text_view_current_color(env: &mut JNIEnv, view: &JObject<'_>, fallback: i32) -> i32 {
    api::j_i32!(env, view, "android/widget/TextView", "getCurrentTextColor", "()I", &[]).unwrap_or(fallback)
}

fn setup_edit_text(env: &mut JNIEnv, host: &HostRuntime, view: &JObject<'_>, multiline: bool) -> Result<(), String> {
    let start = GRAVITY_START;
    if multiline {
        api::j_void!(env, view, "android/widget/TextView", "setSingleLine", "(Z)V", &[JValue::Bool(0)])?;
        api::j_void!(env, view, "android/widget/TextView", "setInputType", "(I)V",
            &[JValue::Int(0x1 | 0x20000 | 0x80000)])?;
        let top = api::gravity(env, "TOP");
        api::set_gravity(env, view, "android/widget/TextView", top | start)?;
        api::j_void!(env, view, "android/widget/TextView", "setHorizontallyScrolling", "(Z)V", &[JValue::Bool(0)])?;
        api::j_void!(env, view, "android/view/View", "setVerticalScrollBarEnabled", "(Z)V", &[JValue::Bool(1)])?;
        api::j_void!(env, view, "android/widget/TextView", "setMinLines", "(I)V", &[JValue::Int(2)])?;
    } else {
        api::j_void!(env, view, "android/widget/TextView", "setSingleLine", "(Z)V", &[JValue::Bool(1)])?;
        api::j_void!(env, view, "android/widget/TextView", "setInputType", "(I)V", &[JValue::Int(0x1 | 0x80000)])?;
        api::j_void!(env, view, "android/widget/TextView", "setImeOptions", "(I)V", &[JValue::Int(6)])?;
        let center_v = api::gravity(env, "CENTER_VERTICAL");
        api::set_gravity(env, view, "android/widget/TextView", center_v | start)?;
        api::j_void!(env, view, "android/widget/TextView", "setSelectAllOnFocus", "(Z)V", &[JValue::Bool(0)])?;
    }
    let empty: JObject = jstring(env, "")?.into();
    api::j_void!(env, view, "android/widget/TextView", "setHint", "(Ljava/lang/CharSequence;)V",
        &[JValue::Object(&empty)])?;
    api::set_text(env, view, "")?;
    let _ = host;
    Ok(())
}

fn compact_button<'local>(env: &mut JNIEnv<'local>, host: &HostRuntime, label: &str,
) -> Result<JObject<'local>, String> {
    let button = api::new_view(env, "android/widget/Button", host)?;
    api::set_text(env, &button, label)?;
    api::j_void!(env, &button, "android/widget/Button", "setAllCaps", "(Z)V", &[JValue::Bool(0)])?;
    let center = api::gravity(env, "CENTER");
    api::set_gravity(env, &button, "android/widget/TextView", center)?;
    api::j_void!(env, &button, "android/widget/TextView", "setTextSize", "(IF)V",
        &[JValue::Int(2), JValue::Float(14.0)])?;
    api::set_padding(env, &button, 0, 0, 0, 0)?;
    api::j_void!(env, &button, "android/widget/TextView", "setMinWidth", "(I)V", &[JValue::Int(0)])?;
    api::j_void!(env, &button, "android/widget/TextView", "setMinimumWidth", "(I)V", &[JValue::Int(0)])?;
    api::j_void!(env, &button, "android/widget/TextView", "setMinHeight", "(I)V", &[JValue::Int(0)])?;
    api::j_void!(env, &button, "android/widget/TextView", "setMinimumHeight", "(I)V", &[JValue::Int(0)])?;
    api::j_void!(env, &button, "android/widget/TextView", "setIncludeFontPadding", "(Z)V", &[JValue::Bool(0)])?;
    api::j_void!(env, &button, "android/view/View", "setFocusable", "(Z)V", &[JValue::Bool(0)])?;
    api::j_void!(env, &button, "android/view/View", "setFocusableInTouchMode", "(Z)V", &[JValue::Bool(0)])?;
    Ok(button)
}

fn combo_box_background<'local>(env: &mut JNIEnv<'local>, host: &HostRuntime, fill_color: i32,
) -> Result<JObject<'local>, String> {
    let bg_box = jnew!(env, "android/graphics/drawable/GradientDrawable", "()V", &[])?;
    api::j_void!(env, &bg_box, "android/graphics/drawable/GradientDrawable", "setShape", "(I)V", &[JValue::Int(0)])?;
    api::j_void!(env, &bg_box, "android/graphics/drawable/GradientDrawable", "setCornerRadius", "(F)V",
        &[JValue::Float(api::dp(host, 4.0) as f32)])?;
    api::j_void!(env, &bg_box, "android/graphics/drawable/GradientDrawable", "setColor", "(I)V",
        &[JValue::Int(fill_color)])?;
    api::j_void!(env, &bg_box, "android/graphics/drawable/GradientDrawable", "setStroke", "(II)V",
        &[JValue::Int(api::dp(host, 1.0).max(1)), JValue::Int(host.android_theme.border)])?;
    let arrow_id = jget_static!(env, "android/R$drawable", "arrow_down_float", "I").and_then(ret_int).unwrap_or(0);
    let arrow = if arrow_id != 0 {
        match api::j_obj!(env, host.activity.as_obj(), "android/content/Context", "getDrawable", "(I)Landroid/graphics/drawable/Drawable;",
            &[JValue::Int(arrow_id)]) {
            Ok(drawable) if !drawable.is_null() => {
                let _ = api::j_obj!(env, &drawable, "android/graphics/drawable/Drawable", "mutate", "()Landroid/graphics/drawable/Drawable;",
                    &[]);
                let _ = api::j_void!(env, &drawable, "android/graphics/drawable/Drawable", "setTint", "(I)V",
                    &[JValue::Int(host.android_theme.foreground)]);
                Some(drawable)
            }
            _ => None,
        }
    } else {
        None
    };
    if let Some(arrow) = arrow {
        let edges = object_array(env, "android/graphics/drawable/Drawable", &[bg_box, arrow])?;
        let layers = jnew!(env, "android/graphics/drawable/LayerDrawable",
            "([Landroid/graphics/drawable/Drawable;)V", &[JValue::Object(&edges)])?;
        let layer_width = api::dp(host, 12.0).max(1);
        api::j_void!(env, &layers, "android/graphics/drawable/LayerDrawable", "setLayerWidth", "(II)V",
            &[JValue::Int(1), JValue::Int(layer_width)])?;
        api::j_void!(env, &layers, "android/graphics/drawable/LayerDrawable", "setLayerHeight", "(II)V",
            &[JValue::Int(1), JValue::Int(layer_width)])?;
        let center_v = api::gravity(env, "CENTER_VERTICAL");
        api::j_void!(env, &layers, "android/graphics/drawable/LayerDrawable", "setLayerGravity", "(II)V",
            &[JValue::Int(1), JValue::Int(GRAVITY_END | center_v)])?;
        api::j_void!(env, &layers, "android/graphics/drawable/LayerDrawable", "setLayerInsetRight", "(II)V",
            &[JValue::Int(1), JValue::Int(api::dp(host, 12.0))])?;
        return Ok(layers);
    }
    Ok(bg_box)
}

fn set_compound_icon(env: &mut JNIEnv, host: &HostRuntime, view: &JObject<'_>, bytes: &[u8], icon_size_dp: i32,
    kind: i32) -> Result<(), String> {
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
            let size_px = api::dp(host, size_dp as f32).max(1);
            let resources = get_resources(env, host)?;
            let bd = jnew!(env, "android/graphics/drawable/BitmapDrawable",
                "(Landroid/content/res/Resources;Landroid/graphics/Bitmap;)V", &[JValue::Object(&resources), JValue::Object(&bitmap)])?;
            api::j_void!(env, &bd, "android/graphics/drawable/Drawable", "setBounds", "(IIII)V",
                &[JValue::Int(0), JValue::Int(0), JValue::Int(size_px), JValue::Int(size_px)])?;
            api::j_void!(env, view, "android/widget/TextView", "setCompoundDrawablePadding", "(I)V",
                &[JValue::Int(api::dp(host, 4.0))])?;
            drawable = Some(bd);
        }
    }
    let null = JObject::null();
    match drawable {
        Some(d) => api::j_void!(env, view, "android/widget/TextView", "setCompoundDrawablesRelative", "(Landroid/graphics/drawable/Drawable;Landroid/graphics/drawable/Drawable;Landroid/graphics/drawable/Drawable;Landroid/graphics/drawable/Drawable;)V",
            &[JValue::Object(&d), JValue::Object(&null), JValue::Object(&null), JValue::Object(&null)]),
        None => api::j_void!(env, view, "android/widget/TextView", "setCompoundDrawablesRelative", "(Landroid/graphics/drawable/Drawable;Landroid/graphics/drawable/Drawable;Landroid/graphics/drawable/Drawable;Landroid/graphics/drawable/Drawable;)V",
            &[JValue::Object(&null), JValue::Object(&null), JValue::Object(&null), JValue::Object(&null)]),
    }
}

fn utf16_offset(text: &str, char_index: usize) -> usize {
    let total = text.encode_utf16().count();
    text.chars().take(char_index).map(|ch| ch.len_utf16()).sum::<usize>().min(total)
}

fn apply_selection_values(env: &mut JNIEnv, view: &JObject<'_>, sel_mode: i32, sel_start: i32, sel_end: i32) {
    let text = api::get_text(env, view);
    let total = text.encode_utf16().count();
    let (start, end) = match sel_mode {
        1 => (0, total), 2 => {
            let a = utf16_offset(&text, sel_start.max(0) as usize);
            let b = utf16_offset(&text, sel_end.max(0) as usize);
            if b > a { (a, b) } else { (a, a) }
        }
        _ => (0, 0),
    };
    if start == end {
        let _ = api::j_void!(env, view, "android/widget/EditText", "setSelection", "(I)V", &[JValue::Int(start as i32)]);
    } else {
        let _ = api::j_void!(env, view, "android/widget/EditText", "setSelection", "(II)V",
            &[JValue::Int(start as i32), JValue::Int(end as i32)]);
    }
}

fn set_edit_text_and_selection(env: &mut JNIEnv, view: &JObject<'_>, text: &str, state: &State) {
    let current = api::get_text(env, view);
    guard_if!(current == text);
    let _ = api::set_text(env, view, text);
    when!(state.sel_set, apply_selection_values(env, view, state.sel_mode, state.sel_start, state.sel_end););
}

fn apply_password_values(env: &mut JNIEnv, host: &HostRuntime, view: &JObject<'_>, state: &State, kind: i32) {
    let mut input_type = 0x1 | 0x80000;
    when!(state.password, input_type |= 0x80;);
    let _ = api::j_void!(env, view, "android/widget/TextView", "setInputType", "(I)V", &[JValue::Int(input_type)]);
    if kind == KIND_TEXT_FIELD {
        let _ = api::j_void!(env, view, "android/widget/TextView", "setSingleLine", "(Z)V", &[JValue::Bool(1)]);
    }
    if state.password {
        if let Ok(value) = jcall_static!(env, "android/text/method/PasswordTransformationMethod",
            "getInstance", "()Landroid/text/method/PasswordTransformationMethod;", &[]).and_then(ret_object)
        {
            let _ = api::j_void!(env, view, "android/widget/TextView", "setTransformationMethod", "(Landroid/text/method/TransformationMethod;)V",
                &[JValue::Object(&value)]);
        }
    } else {
        let _ = api::j_void!(env, view, "android/widget/TextView", "setTransformationMethod", "(Landroid/text/method/TransformationMethod;)V",
            &[JValue::Object(&JObject::null())]);
    }
    if kind == KIND_TEXT_FIELD {
        let _ = set_compound_icon(env, host, view, &state.icon_bytes, state.icon_size_dp, kind);
    }
    when!(state.sel_set, apply_selection_values(env, view, state.sel_mode, state.sel_start, state.sel_end););
}

fn format_double(value: f64, decimals: i32) -> String {
    let safe = decimals.clamp(0, 20) as usize;
    format!("{:.*}", safe, value)
}

fn parse_double_text(text: &str) -> Option<f64> {
    let cleaned = text.trim().replace('\u{a0}', "");
    if_ok!(value = cleaned.parse::<f64>(), guard_if!(value.is_finite(), Some(value)););
    if_ok!(value = cleaned.replace(',', ".").parse::<f64>(), guard_if!(value.is_finite(), Some(value)););
    None
}

fn parse_int_text(text: &str) -> Option<i64> {
    let cleaned = text.trim().replace(',', "").replace('\u{a0}', "");
    cleaned.parse::<i64>().ok()
}

fn format_date(year: i32, month: i32, day: i32) -> String { format!("{year:04}-{month:02}-{day:02}") }

fn format_time(hour: i32, minute: i32, second: i32) -> String { format!("{hour:02}:{minute:02}:{second:02}") }

pub(in crate::ports::android) fn parse_date_text(text: &str) -> Option<(i32, i32, i32)> {
    let parts: Vec<&str> = text.trim().split('-').collect();
    guard_if!(parts.len() != 3, None);
    let year = parts[0].trim().parse::<i32>().ok()?;
    let month = parts[1].trim().parse::<i32>().ok()?;
    let day = parts[2].trim().parse::<i32>().ok()?;
    guard_if!(!(1..=9999).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day), None);
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let max_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31, 4 | 6 | 9 | 11 => 30, 2 if leap => 29, 2 => 28, _ => 0,
    };
    guard_if!(day > max_day, None);
    Some((year, month, day))
}

pub(in crate::ports::android) fn parse_time_text(text: &str) -> Option<(i32, i32, i32)> {
    let parts: Vec<&str> = text.trim().split(':').collect();
    guard_if!(parts.len() < 2 || parts.len() > 3, None);
    let hour = parts[0].trim().parse::<i32>().ok()?;
    let minute = parts[1].trim().parse::<i32>().ok()?;
    let second = if parts.len() == 3 { parts[2].trim().parse::<i32>().ok()? } else { 0 };
    guard_if!(!(0..24).contains(&hour) || !(0..60).contains(&minute) || !(0..60).contains(&second), None);
    Some((hour, minute, second))
}

fn current_date_values(env: &mut JNIEnv) -> (i32, i32, i32) {
    let cal = match jnew!(env, "java/util/GregorianCalendar", "()V", &[]) {
        Ok(cal) => cal, Err(_) => return (1970, 1, 1),
    };
    let get = |env: &mut JNIEnv, field: i32| -> i32 {
        api::j_i32!(env, &cal, "java/util/Calendar", "get", "(I)I", &[JValue::Int(field)]).unwrap_or(0)
    };
    let year = get(env, 1);
    let month = get(env, 2) + 1;
    let day = get(env, 5);
    (year, month, day)
}

fn current_time_values(env: &mut JNIEnv) -> (i32, i32, i32) {
    let cal = match jnew!(env, "java/util/GregorianCalendar", "()V", &[]) {
        Ok(cal) => cal, Err(_) => return (0, 0, 0),
    };
    let get = |env: &mut JNIEnv, field: i32| -> i32 {
        api::j_i32!(env, &cal, "java/util/Calendar", "get", "(I)I", &[JValue::Int(field)]).unwrap_or(0)
    };
    (get(env, 11), get(env, 12), get(env, 13))
}

fn setup_spin_field(env: &mut JNIEnv, host: &HostRuntime, field: &JObject<'_>, handle: u64, is_double: bool,
) -> Result<(), String> {
    api::j_void!(env, field, "android/widget/TextView", "setSingleLine", "(Z)V", &[JValue::Bool(1)])?;
    let end = GRAVITY_END;
    let center_v = api::gravity(env, "CENTER_VERTICAL");
    api::set_gravity(env, field, "android/widget/TextView", end | center_v)?;
    api::j_void!(env, field, "android/widget/TextView", "setImeOptions", "(I)V", &[JValue::Int(6)])?;
    let p = api::dp(host, 8.0);
    let pv = api::dp(host, 4.0);
    api::set_padding(env, field, p, pv, p, pv)?;
    let input_type = 0x2 | 0x1000 | if is_double { 0x2000 } else { 0 };
    api::j_void!(env, field, "android/widget/TextView", "setInputType", "(I)V", &[JValue::Int(input_type)])?;
    attach_focus(env, host, handle, field)?;
    let editor = api::listener_editor_action(env, host, handle)?;
    api::j_void!(env, field, "android/widget/TextView", "setOnEditorActionListener", "(Landroid/widget/TextView$OnEditorActionListener;)V",
        &[JValue::Object(&editor)])?;
    Ok(())
}

fn apply_list_selection_values(env: &mut JNIEnv, list: &GlobalRef, options_len: usize, selection: &[usize]) {
    let _ = api::j_void!(env, list, "android/widget/ListView", "clearChoices", "()V", &[]);
    let mut first = -1i32;
    for &index in selection {
        if index < options_len {
            let _ = api::j_void!(env, list, "android/widget/ListView", "setItemChecked", "(IZ)V",
                &[JValue::Int(index as i32), JValue::Bool(1)]);
            when!(first < 0, first = index as i32;);
        }
    }
    if first >= 0 {
        let _ = api::j_void!(env, list, "android/widget/ListView", "setSelection", "(I)V", &[JValue::Int(first)]);
    }
}

fn apply_list_options_values(env: &mut JNIEnv, adapter: &GlobalRef, list: Option<&GlobalRef>, options: &[String],
    selection: &[usize]) {
    let _ = api::j_void!(env, adapter, "android/widget/ArrayAdapter", "clear", "()V", &[]);
    for option in options {
        local_frame(env, |env| {
            if let Ok(value) = jstring(env, option) {
                let obj: JObject = value.into();
                let _ = api::j_void!(env, adapter, "android/widget/ArrayAdapter", "add", "(Ljava/lang/Object;)V",
                    &[JValue::Object(&obj)]);
            }
        });
    }
    let _ = api::j_void!(env, adapter, "android/widget/ArrayAdapter", "notifyDataSetChanged", "()V", &[]);
    if_some!(list = list, apply_list_selection_values(env, list, options.len(), selection););
}

fn populate_combo_values(env: &mut JNIEnv, adapter: &GlobalRef, spinner: Option<&GlobalRef>, options: &[String],
    chosen: i32) {
    let _ = api::j_void!(env, adapter, "android/widget/ArrayAdapter", "clear", "()V", &[]);
    for option in options {
        local_frame(env, |env| {
            if let Ok(value) = jstring(env, option) {
                let obj: JObject = value.into();
                let _ = api::j_void!(env, adapter, "android/widget/ArrayAdapter", "add", "(Ljava/lang/Object;)V",
                    &[JValue::Object(&obj)]);
            }
        });
    }
    let _ = api::j_void!(env, adapter, "android/widget/ArrayAdapter", "notifyDataSetChanged", "()V", &[]);
    if chosen >= 0 {
        if let Some(spinner) = spinner {
            let _ = api::j_void!(env, spinner, "android/widget/AdapterView", "setSelection", "(I)V",
                &[JValue::Int(chosen)]);
        }
    }
}

fn apply_image_values(env: &mut JNIEnv, host: &HostRuntime, image_view: Option<&GlobalRef>,
    fallback: Option<&GlobalRef>, bytes: &[u8], source: &str, icon_size_dp: i32) {
    let (Some(image_view), Some(fallback)) = (image_view, fallback) else {
        return;
    };
    let bitmap = if !bytes.is_empty() { api::decode_bitmap(env, bytes).ok().flatten() } else { None };
    if let Some(mut bitmap) = bitmap {
        let (mut w, mut h) = api::bitmap_size(env, &bitmap);
        let scale_type_name = if icon_size_dp > 0 { "CENTER" } else { "FIT_CENTER" };
        if icon_size_dp > 0 {
            let max_px = api::dp(host, icon_size_dp as f32).max(1);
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
        if let Ok(scale_type) = jget_static!(env, "android/widget/ImageView$ScaleType",
            scale_type_name, "Landroid/widget/ImageView$ScaleType;").and_then(ret_object)
        {
            let _ = api::j_void!(env, image_view, "android/widget/ImageView", "setScaleType", "(Landroid/widget/ImageView$ScaleType;)V",
                &[JValue::Object(&scale_type)]);
        }
        let _ = api::j_void!(env, image_view, "android/widget/ImageView", "setImageBitmap", "(Landroid/graphics/Bitmap;)V",
            &[JValue::Object(&bitmap)]);
        let _ = api::set_visibility(env, image_view, api::VIEW_VISIBLE);
        let _ = api::set_visibility(env, fallback, api::VIEW_GONE);
        let _ = (w, h);
    } else {
        if let Ok(fit) = jget_static!(env, "android/widget/ImageView$ScaleType",
            "FIT_CENTER", "Landroid/widget/ImageView$ScaleType;").and_then(ret_object)
        {
            let _ = api::j_void!(env, image_view, "android/widget/ImageView", "setScaleType", "(Landroid/widget/ImageView$ScaleType;)V",
                &[JValue::Object(&fit)]);
        }
        let _ = api::j_void!(env, image_view, "android/widget/ImageView", "setImageDrawable", "(Landroid/graphics/drawable/Drawable;)V",
            &[JValue::Object(&JObject::null())]);
        let _ = api::set_visibility(env, image_view, api::VIEW_GONE);
        let _ = api::set_text(env, fallback, source);
        let _ = api::set_visibility(env, fallback, if source.is_empty() { api::VIEW_GONE } else { api::VIEW_VISIBLE });
    }
}

fn schedule_rich_initial_reset(host: &HostRuntime, handle: u64) {
    let generation = support::lock_or_recover!(host.ui_state.rich_edits).get(&handle)
        .filter(|state| state.initial_reset_pending && !state.user_edited).map(|state| state.generation);
    guard_some!(generation = generation);
    let _ = host.post_ui_delayed(0, move |env, host| {
        rich_initial_reset_pass(env, host, handle, 0, generation);
        Ok(())
    });
}

fn rich_initial_reset_pass(env: &mut JNIEnv, host: &HostRuntime, handle: u64, pass: i32, generation: u64) {
    guard_some!(view = host.view_ref(handle));
    let reset_scroll = |env: &mut JNIEnv, view: &jni::objects::GlobalRef| {
        let _ = api::j_void!(env, view, "android/view/View", "scrollTo", "(II)V", &[JValue::Int(0), JValue::Int(0)]);
        let _ = api::view_set_i32(env, view, "setScrollX", 0);
        let _ = api::view_set_i32(env, view, "setScrollY", 0);
    };
    if pass == 0 {
        let still_pending = {
            let rich = support::lock_or_recover!(host.ui_state.rich_edits);
            match rich.get(&handle) {
                Some(state) => { state.initial_reset_pending && !state.user_edited && state.generation == generation }
                None => false,
            }
        };
        guard_if!(!still_pending);
        let focused = api::j_bool!(env, &view, "android/view/View", "hasFocus", "()Z", &[]).unwrap_or(false);
        if focused {
            if let Some(state) = support::lock_or_recover!(host.ui_state.rich_edits).get_mut(&handle)
            {
                state.initial_reset_pending = false;
                state.generation = state.generation.wrapping_add(1);
            }
            return;
        }
        let width = api::j_i32!(env, &view, "android/view/View", "getWidth", "()I", &[]).unwrap_or(0);
        let height = api::j_i32!(env, &view, "android/view/View", "getHeight", "()I", &[]).unwrap_or(0);
        guard_if!(width <= 0 || height <= 0);
        {
            let mut rich = support::lock_or_recover!(host.ui_state.rich_edits);
            if let Some(state) = rich.get_mut(&handle) {
                if state.initial_reset_pending && !state.user_edited && state.generation == generation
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
            let _ = api::j_void!(env, &view, "android/widget/TextView", "setSelection", "(I)V", &[JValue::Int(0)]);
        }
        reset_scroll(env, &view);
        let _ = host.post_ui_delayed(0, move |env, host| {
            rich_initial_reset_pass(env, host, handle, 1, generation);
            Ok(())
        });
    } else {
        let user_edited = support::lock_or_recover!(host.ui_state.rich_edits).get(&handle)
            .is_some_and(|state| state.user_edited);
        let focused = api::j_bool!(env, &view, "android/view/View", "hasFocus", "()Z", &[]).unwrap_or(false);
        when!(!user_edited && !focused, reset_scroll(env, &view););
    }
}

fn rich_layout_callback(env: &mut JNIEnv, host: &HostRuntime, handle: u64) {
    let pending = {
        let rich = support::lock_or_recover!(host.ui_state.rich_edits);
        rich.get(&handle).is_some_and(|state| state.initial_reset_pending && !state.user_edited)
    };
    guard_if!(!pending);
    guard_some!(view = host.view_ref(handle));
    let width = api::j_i32!(env, &view, "android/view/View", "getWidth", "()I", &[]).unwrap_or(0);
    let height = api::j_i32!(env, &view, "android/view/View", "getHeight", "()I", &[]).unwrap_or(0);
    let focused = api::j_bool!(env, &view, "android/view/View", "hasFocus", "()Z", &[]).unwrap_or(false);
    if width > 0 && height > 0 && !focused {
        let _ = api::j_void!(env, &view, "android/view/View", "scrollTo", "(II)V", &[JValue::Int(0), JValue::Int(0)]);
        schedule_rich_initial_reset(host, handle);
    }
}

struct SuppressedTextGuard<'a> { host: &'a HostRuntime, handle: u64, }

impl<'a> SuppressedTextGuard<'a> {
    fn new(host: &'a HostRuntime, handle: u64) -> Self {
        support::lock_or_recover!(host.ui_state.suppressed_text).insert(handle);
        Self { host, handle }
    }
}

impl Drop for SuppressedTextGuard<'_> {
    fn drop(&mut self) { support::lock_or_recover!(self.host.ui_state.suppressed_text).remove(&self.handle); }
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

fn spans_array<'local>(env: &mut JNIEnv<'local>, builder: &JObject<'_>, length: i32, class_name: &'static str,
) -> Result<jni::objects::JObjectArray<'local>, String> {
    let class = class_ref(env, class_name)?;
    let array = api::j_obj!(env, builder, "android/text/Spanned", "getSpans", "(IILjava/lang/Class;)[Ljava/lang/Object;",
        &[JValue::Int(0), JValue::Int(length), JValue::Object(class.as_obj()), ])?;
    Ok(array.into())
}

fn span_range(env: &mut JNIEnv, builder: &JObject<'_>, span: &JObject<'_>) -> (i32, i32, i32) {
    let start = api::j_i32!(env, builder, "android/text/Spanned", "getSpanStart", "(Ljava/lang/Object;)I", &[JValue::Object(span)]).unwrap_or(0);
    let end = api::j_i32!(env, builder, "android/text/Spanned", "getSpanEnd", "(Ljava/lang/Object;)I", &[JValue::Object(span)]).unwrap_or(0);
    let flags = api::j_i32!(env, builder, "android/text/Spanned", "getSpanFlags", "(Ljava/lang/Object;)I", &[JValue::Object(span)]).unwrap_or(0);
    (start, end, flags)
}

fn replace_color_span(env: &mut JNIEnv, builder: &JObject<'_>, span: &JObject<'_>, class: &'static str, color: i32,
    start: i32, end: i32, flags: i32) -> Result<(), String> {
    let replacement = jnew!(env, class, "(I)V", &[JValue::Int(color)])?;
    api::j_void!(env, builder, "android/text/Spannable", "removeSpan", "(Ljava/lang/Object;)V", &[JValue::Object(span)])?;
    api::j_void!(env, builder, "android/text/Spannable", "setSpan", "(Ljava/lang/Object;III)V",
        &[JValue::Object(&replacement), JValue::Int(start), JValue::Int(end), JValue::Int(flags)])?;
    let _ = env.delete_local_ref(replacement);
    Ok(())
}





fn normalize_rich_html<'local>(env: &mut JNIEnv<'local>, host: &HostRuntime, imported: &JObject<'local>,
) -> Result<JObject<'local>, String> {
    let builder = jnew!(env, "android/text/SpannableStringBuilder", "(Ljava/lang/CharSequence;)V", &[JValue::Object(imported)])?;
    let length = api::j_i32!(env, &builder, "android/text/SpannableStringBuilder", "length", "()I", &[])?;
    let mut url_ranges: Vec<(i32, i32)> = Vec::new();
    let url_array = spans_array(env, &builder, length, "android/text/style/URLSpan")?;
    let url_count = env.get_array_length(&url_array).map_err(|e| format!("get_array_length: {e}"))?;
    for index in 0..url_count {
        let span = env.get_object_array_element(&url_array, index).map_err(|e| format!("get_object_array_element: {e}"))?;
        if !span.is_null() {
            let start = api::j_i32!(env, &builder, "android/text/Spanned", "getSpanStart", "(Ljava/lang/Object;)I", &[JValue::Object(&span)]).unwrap_or(-1);
            let end = api::j_i32!(env, &builder, "android/text/Spanned", "getSpanEnd", "(Ljava/lang/Object;)I", &[JValue::Object(&span)]).unwrap_or(-1);
            when!(start >= 0 && end >= 0, url_ranges.push((start, end)););
        }
        let _ = env.delete_local_ref(span);
    }
    let _ = env.delete_local_ref(JObject::from(url_array));
    if host.android_theme.dark {
        for (class, getter, near_white, _) in [
            ("android/text/style/BackgroundColorSpan", "getBackgroundColor", true, 0),
            ("android/text/style/ForegroundColorSpan", "getForegroundColor", false, 1)] {
            let spans = spans_array(env, &builder, length, class)?;
            let count = env.get_array_length(&spans).map_err(|e| format!("get_array_length: {e}"))?;
            for index in 0..count {
                let span = env.get_object_array_element(&spans, index).map_err(|e| format!("get_object_array_element: {e}"))?;
                if !span.is_null() {
                    let color = api::j_i32!(env, &span, class, getter, "()I", &[]).unwrap_or(0);
                    let matches = if near_white { is_near_white(color) } else { is_near_black(color) };
                    if matches {
                        let (start, end, flags) = span_range(env, &builder, &span);
                        let replacement_color = if near_white {
                            host.android_theme.background
                        } else {
                            let overlaps = url_ranges.iter().any(|&(s, e)| s < end && start < e);
                            if overlaps { host.android_theme.link } else { host.android_theme.foreground }
                        };
                        replace_color_span(env, &builder, &span, class, replacement_color, start, end, flags)?;
                    }
                }
                let _ = env.delete_local_ref(span);
            }
            let _ = env.delete_local_ref(JObject::from(spans));
        }
    }
    let links = spans_array(env, &builder, length, "android/text/style/URLSpan")?;
    let link_count = env.get_array_length(&links).map_err(|e| format!("get_array_length: {e}"))?;
    for index in 0..link_count {
        local_frame(env, |env| -> Result<(), String> {
            let span = env.get_object_array_element(&links, index).map_err(|e| format!("get_object_array_element: {e}"))?;
            guard_if!(span.is_null(), Ok(()));
            let (start, end, flags) = span_range(env, &builder, &span);
            let url = api::j_obj!(env, &span, "android/text/style/URLSpan", "getURL", "()Ljava/lang/String;", &[]).ok()
                .and_then(|value| to_string(env, &value)).unwrap_or_default();
            api::j_void!(env, &builder, "android/text/Spannable", "removeSpan", "(Ljava/lang/Object;)V", &[JValue::Object(&span)])?;
            if !url.is_empty() {
                let url_obj: JObject = jstring(env, &url)?.into();
                let replacement = jnew!(env, "dev/rsfusion/android/host/AndroidHost$HostLinkSpan",
                    "(Ljava/lang/String;Ldev/rsfusion/android/host/AndroidHost;I)V", &[JValue::Object(&url_obj), JValue::Object(host.ui.as_obj()), JValue::Int(host.android_theme.link), ])?;
                api::j_void!(env, &builder, "android/text/Spannable", "setSpan", "(Ljava/lang/Object;III)V",
                    &[JValue::Object(&replacement), JValue::Int(start), JValue::Int(end), JValue::Int(flags | 33), ])?;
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
            let _ = api::j_void!(env, field, "android/widget/EditText", "setSelection", "(I)V",
                &[JValue::Int(text.encode_utf16().count().min(i32::MAX as usize) as i32)]);
        }
    }
}

// ---- Creation --------------------------------------------------------------

pub(super) fn create(backend: &mut AndroidBackend, id: EltId, handle: u64, kind: i32, parent: Option<u64>, window: u64,
) -> bool {
    guard_some!(host = backend.host.clone());
    let theme = host.android_theme.clone();
    let initial = State::new(theme.foreground);
    let result = host.call_ui(move |env, host| {
        let mut state = initial;
        let view: JObject = match kind {
            KIND_CONTAINER => {
                let view = api::new_view(env, "android/widget/FrameLayout", host)?;
                api::j_void!(env, &view, "android/view/ViewGroup", "setClipChildren", "(Z)V", &[JValue::Bool(1)])?;
                view
            }
            KIND_BUTTON => {
                let view = api::new_view(env, "android/widget/Button", host)?;
                api::j_void!(env, &view, "android/widget/Button", "setAllCaps", "(Z)V", &[JValue::Bool(0)])?;
                attach_click_focus(env, host, handle, &view)?;
                state.default_text_color = text_view_current_color(env, &view, theme.foreground);
                view
            }
            KIND_TEXT => {
                let view = api::new_view(env, "android/widget/TextView", host)?;
                let center_v = api::gravity(env, "CENTER_VERTICAL");
                api::set_gravity(env, &view, "android/widget/TextView", center_v | GRAVITY_START)?;
                api::set_text(env, &view, "")?;
                attach_focus(env, host, handle, &view)?;
                state.default_text_color = text_view_current_color(env, &view, theme.foreground);
                view
            }
            KIND_TEXT_FIELD | KIND_TEXT_AREA => {
                let view = api::new_view(env, "android/widget/EditText", host)?;
                let multiline = kind == KIND_TEXT_AREA;
                setup_edit_text(env, host, &view, multiline)?;
                let watcher = api::listener_text_watcher(env, host, handle)?;
                set_text_watcher(env, &view, &watcher)?;
                attach_focus(env, host, handle, &view)?;
                state.default_text_color = text_view_current_color(env, &view, theme.foreground);
                view
            }
            KIND_RICH_TEXT_AREA => {
                let view = api::new_view(env, "android/widget/EditText", host)?;
                setup_edit_text(env, host, &view, true)?;
                api::set_text_color(env, &view, theme.foreground)?;
                api::j_void!(env, &view, "android/widget/TextView", "setHintTextColor", "(I)V",
                    &[JValue::Int(theme.muted_foreground)])?;
                api::j_void!(env, &view, "android/widget/TextView", "setLinkTextColor", "(I)V",
                    &[JValue::Int(theme.link)])?;
                api::j_void!(env, &view, "android/widget/TextView", "setHighlightColor", "(I)V",
                    &[JValue::Int(theme.selection)])?;
                api::j_void!(env, &view, "android/widget/TextView", "setLinksClickable", "(Z)V", &[JValue::Bool(1)])?;
                if let Ok(movement) = jcall_static!(env, "android/text/method/LinkMovementMethod",
                    "getInstance", "()Landroid/text/method/MovementMethod;", &[]).and_then(ret_object)
                {
                    api::j_void!(env, &view, "android/widget/TextView", "setMovementMethod", "(Landroid/text/method/MovementMethod;)V",
                        &[JValue::Object(&movement)])?;
                }
                let watcher = api::listener_html_text_watcher(env, host, handle)?;
                set_text_watcher(env, &view, &watcher)?;
                attach_focus(env, host, handle, &view)?;
                let layout_cb = host.register_callback(move |env, host, _i, _l, _d, _t| {
                    rich_layout_callback(env, host, handle);
                });
                state.callback_ids.push(layout_cb);
                if let Ok(layout_listener) = api::listener_layout_change(env, host, layout_cb) {
                    let _ = api::j_void!(env, &view, "android/view/View", "addOnLayoutChangeListener", "(Landroid/view/View$OnLayoutChangeListener;)V",
                        &[JValue::Object(&layout_listener)]);
                }
                state.default_text_color = text_view_current_color(env, &view, theme.foreground);
                view
            }
            KIND_CHECK_BOX | KIND_RADIO_BUTTON => {
                let class = if kind == KIND_CHECK_BOX { "android/widget/CheckBox" } else {
                    "android/widget/RadioButton"
                };
                let view = api::new_view(env, class, host)?;
                api::set_minimum_size(env, &view, 0, api::dp(host, 48.0))?;
                if kind == KIND_CHECK_BOX {
                    let listener = api::listener_checked(env, host, handle)?;
                    api::j_void!(env, &view, "android/widget/CompoundButton", "setOnCheckedChangeListener", "(Landroid/widget/CompoundButton$OnCheckedChangeListener;)V",
                        &[JValue::Object(&listener)])?;
                } else {
                    let listener = api::listener_click(env, host, handle)?;
                    set_on_click(env, &view, &listener)?;
                }
                attach_focus(env, host, handle, &view)?;
                state.default_text_color = text_view_current_color(env, &view, theme.foreground);
                view
            }
            KIND_COMBO_BOX => {
                let spinner = api::new_view(env, "android/widget/Spinner", host)?;
                api::set_minimum_size(env, &spinner, 0, api::dp(host, 48.0))?;
                api::set_padding(env, &spinner, api::dp(host, 12.0), 0, api::dp(host, 36.0), 0)?;
                let bg = combo_box_background(env, host, theme.surface)?;
                api::set_background_drawable(env, &spinner, Some(&bg))?;
                let layout_id = jget_static!(env, "android/R$layout", "simple_spinner_item", "I").and_then(ret_int)?;
                let dropdown_id = jget_static!(env, "android/R$layout", "simple_spinner_dropdown_item", "I")
                    .and_then(ret_int)?;
                let adapter = api::new_color_adapter(env, host, layout_id, &[])?;
                api::j_void!(env, &adapter, "android/widget/ArrayAdapter", "setDropDownViewResource", "(I)V",
                    &[JValue::Int(dropdown_id)])?;
                api::j_void!(env, &spinner, "android/widget/Spinner", "setAdapter", "(Landroid/widget/SpinnerAdapter;)V",
                    &[JValue::Object(&adapter)])?;
                let listener = api::listener_item_selected(env, host, handle)?;
                api::j_void!(env, &spinner, "android/widget/AdapterView", "setOnItemSelectedListener", "(Landroid/widget/AdapterView$OnItemSelectedListener;)V",
                    &[JValue::Object(&listener)])?;
                attach_focus(env, host, handle, &spinner)?;
                state.combo_adapter = Some(global_ref(env, &adapter)?);
                state.combo_spinner = Some(global_ref(env, &spinner)?);
                spinner
            }
            KIND_LIST_BOX => {
                let list = api::new_view(env, "android/widget/ListView", host)?;
                api::j_void!(env, &list, "android/widget/ListView", "setChoiceMode", "(I)V", &[JValue::Int(1)])?;
                api::j_void!(env, &list, "android/widget/ListView", "setItemsCanFocus", "(Z)V", &[JValue::Bool(0)])?;
                let layout_id = jget_static!(env, "android/R$layout", "simple_list_item_1", "I").and_then(ret_int)?;
                let adapter = api::new_color_adapter(env, host, layout_id, &[])?;
                api::j_void!(env, &list, "android/widget/ListView", "setAdapter", "(Landroid/widget/ListAdapter;)V",
                    &[JValue::Object(&adapter)])?;
                let listener = api::listener_list_click(env, host, handle)?;
                api::j_void!(env, &list, "android/widget/AdapterView", "setOnItemClickListener", "(Landroid/widget/AdapterView$OnItemClickListener;)V",
                    &[JValue::Object(&listener)])?;
                attach_focus(env, host, handle, &list)?;
                state.list_adapter = Some(global_ref(env, &adapter)?);
                state.list_view = Some(global_ref(env, &list)?);
                list
            }
            KIND_PROGRESS_BAR => {
                let container = api::new_view(env, "android/widget/FrameLayout", host)?;
                let style_attr = jget_static!(env, "android/R$attr", "progressBarStyleHorizontal", "I")
                    .and_then(ret_int)?;
                let bar = jnew!(env, "android/widget/ProgressBar",
                    "(Landroid/content/Context;Landroid/util/AttributeSet;I)V", &[JValue::Object(host.activity.as_obj()), JValue::Object(&JObject::null()), JValue::Int(style_attr), ])?;
                api::j_void!(env, &bar, "android/widget/ProgressBar", "setMax", "(I)V", &[JValue::Int(1000)])?;
                api::j_void!(env, &bar, "android/widget/ProgressBar", "setProgress", "(I)V", &[JValue::Int(0)])?;
                let center_v = api::gravity(env, "CENTER_VERTICAL");
                api::add_frame_gravity(env, &container, &bar, -1, api::dp(host, 8.0).max(1), center_v)?;
                let label = api::new_view(env, "android/widget/TextView", host)?;
                let center = api::gravity(env, "CENTER");
                api::set_gravity(env, &label, "android/widget/TextView", center)?;
                api::j_void!(env, &label, "android/widget/TextView", "setTextSize", "(IF)V",
                    &[JValue::Int(2), JValue::Float(12.0)])?;
                api::set_text_color(env, &label, theme.foreground)?;
                api::set_text(env, &label, "0%")?;
                api::j_void!(env, &label, "android/widget/TextView", "setIncludeFontPadding", "(Z)V",
                    &[JValue::Bool(0)])?;
                api::set_visibility(env, &label, api::VIEW_GONE)?;
                api::add_frame_gravity(env, &container, &label, -1, -1, 0)?;
                state.progress_bar = Some(global_ref(env, &bar)?);
                state.progress_label = Some(global_ref(env, &label)?);
                container
            }
            KIND_SLIDER => {
                let seek = api::new_view(env, "android/widget/SeekBar", host)?;
                api::j_void!(env, &seek, "android/widget/ProgressBar", "setMax", "(I)V", &[JValue::Int(99)])?;
                api::j_void!(env, &seek, "android/widget/ProgressBar", "setProgress", "(I)V", &[JValue::Int(0)])?;
                let listener = api::listener_slider(env, host, handle)?;
                api::j_void!(env, &seek, "android/widget/SeekBar", "setOnSeekBarChangeListener", "(Landroid/widget/SeekBar$OnSeekBarChangeListener;)V",
                    &[JValue::Object(&listener)])?;
                attach_focus(env, host, handle, &seek)?;
                state.seek_bar = Some(global_ref(env, &seek)?);
                seek
            }
            KIND_SPIN_BOX | KIND_DOUBLE_SPIN_BOX => {
                let is_double = kind == KIND_DOUBLE_SPIN_BOX;
                let container = api::new_view(env, "android/widget/LinearLayout", host)?;
                api::j_void!(env, &container, "android/widget/LinearLayout", "setOrientation", "(I)V",
                    &[JValue::Int(0)])?;
                let field = api::new_view(env, "android/widget/EditText", host)?;
                setup_spin_field(env, host, &field, handle, is_double)?;
                let initial = if is_double { format_double(state.dspin_value, state.dspin_decimals) } else {
                    state.spin_value.to_string()
                };
                api::set_text(env, &field, &initial)?;
                let field_bg = clone_default_bg(env, host, &field);
                let field_color = text_view_current_color(env, &field, theme.foreground);
                let stepper = api::make_linear(env, host, false, false)?;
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
                let field_params = api::linear_params(env, 0, -1, 1.0)?;
                let minus_params = api::linear_params(env, 0, -1, 1.0)?;
                let plus_params = api::linear_params(env, 0, -1, 1.0)?;
                let stepper_params = api::linear_params(env, api::dp(host, 96.0), -1, 0.0)?;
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
                api::j_void!(env, &field, "android/widget/Button", "setAllCaps", "(Z)V", &[JValue::Bool(0)])?;
                let center_v = api::gravity(env, "CENTER_VERTICAL");
                api::set_gravity(env, &field, "android/widget/TextView", GRAVITY_START | center_v)?;
                api::set_padding(env, &field, api::dp(host, 12.0), 0, api::dp(host, 12.0), 0)?;
                api::set_minimum_size(env, &field, 0, api::dp(host, 48.0))?;
                api::j_void!(env, &field, "android/view/View", "setFocusable", "(Z)V", &[JValue::Bool(1)])?;
                api::j_void!(env, &field, "android/view/View", "setFocusableInTouchMode", "(Z)V", &[JValue::Bool(1)])?;
                let initial = if is_date { format_date(state.date_year, state.date_month, state.date_day) } else {
                    format_time(state.time_hour, state.time_minute, state.time_second)
                };
                api::set_text(env, &field, &initial)?;
                api::set_content_description(env, &field, if is_date { "Date" } else { "Time" })?;
                let click = api::listener_click(env, host, handle)?;
                set_on_click(env, &field, &click)?;
                attach_focus(env, host, handle, &field)?;
                api::add_frame_gravity(env, &container, &field, -1, -1, 0)?;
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
                if let Ok(scale_type) = jget_static!(env, "android/widget/ImageView$ScaleType",
                    "FIT_CENTER", "Landroid/widget/ImageView$ScaleType;").and_then(ret_object)
                {
                    api::j_void!(env, &image, "android/widget/ImageView", "setScaleType", "(Landroid/widget/ImageView$ScaleType;)V",
                        &[JValue::Object(&scale_type)])?;
                }
                api::set_visibility(env, &image, api::VIEW_GONE)?;
                let fallback = api::new_view(env, "android/widget/TextView", host)?;
                api::set_text_color(env, &fallback, theme.foreground)?;
                let top = api::gravity(env, "TOP");
                api::set_gravity(env, &fallback, "android/widget/TextView", top | GRAVITY_START)?;
                api::set_visibility(env, &fallback, api::VIEW_GONE)?;
                let image_params = api::frame_params(env, -1, -1, 0)?;
                let fallback_params = api::frame_params(env, -1, -1, 0)?;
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
                api::j_void!(env, &view, "android/view/View", "setClickable", "(Z)V", &[JValue::Bool(1)])?;
                api::j_void!(env, &view, "android/view/View", "setFocusable", "(Z)V", &[JValue::Bool(1)])?;
                let flags = api::j_i32!(env, &view, "android/widget/TextView", "getPaintFlags", "()I", &[])?;
                api::j_void!(env, &view, "android/widget/TextView", "setPaintFlags", "(I)V", &[JValue::Int(flags | 8)])?;
                api::set_text_color(env, &view, theme.link)?;
                attach_click_focus(env, host, handle, &view)?;
                state.default_text_color = theme.link;
                view
            }
            KIND_H_LINE | KIND_V_LINE => {
                let cell = api::new_view(env, "android/widget/FrameLayout", host)?;
                api::j_void!(env, &cell, "android/view/ViewGroup", "setClipChildren", "(Z)V", &[JValue::Bool(1)])?;
                let line = api::new_view(env, "android/view/View", host)?;
                api::set_background_color(env, &line, theme.border)?;
                let params = if kind == KIND_H_LINE {
                    let center_v = api::gravity(env, "CENTER_VERTICAL");
                    api::frame_params(env, -1, api::dp(host, 1.0).max(1), center_v)?
                } else {
                    let center_h = api::gravity(env, "CENTER_HORIZONTAL");
                    api::frame_params(env, api::dp(host, 1.0).max(1), -1, center_h)?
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
        let target = if window != 0 { host.view_ref(window).unwrap_or_else(|| host.content.clone()) } else {
            host.content.clone()
        };
        api::add_frame_origin(env, &target, &view)?;
        Ok((global, state))
    });
    let Ok((view, state)) = result else {
        support::log_error("native widget creation failed");
        return false;
    };
    support::lock_or_recover!(host.ui_state.views).insert(handle, super::super::runtime::ViewEntry {
                view, parent, window,
            });
    if matches!(kind, KIND_SPIN_BOX | KIND_DOUBLE_SPIN_BOX) {
        let target = if kind == KIND_SPIN_BOX { state.spin_field.clone() } else { state.dspin_field.clone() };
        if_some!(target = target, bridge::register_focus_target(&host, handle, target););
    } else if matches!(kind, KIND_DATE_PICKER | KIND_TIME_PICKER) {
        if_some!(button = state.picker_button.clone(), bridge::register_focus_target(&host, handle, button););
    } else if kind == KIND_RICH_TEXT_AREA {
        support::lock_or_recover!(host.ui_state.rich_edits).insert(handle, RichEditState {
                    user_edited: false, initial_reset_pending: false, generation: 0,
                });
    }
    backend.widget_states.insert(id, state);
    true
}

pub(in crate::ports::android) fn apply_focus_selection(backend: &AndroidBackend, id: EltId, handle: u64) {
    guard_some!(host = backend.host.clone());
    guard_some!(state = backend.widget_states.get(&id).cloned());
    guard_if!(!state.sel_set);
    let _ = host.post_ui(move |env, host| {
        if_some!(view = host.view_ref(handle),
            apply_selection_values(env, &view, state.sel_mode, state.sel_start, state.sel_end););
        Ok(())
    });
}

// ---- Property application --------------------------------------------------

fn post_set_text_target(host: &HostRuntime, target: Option<GlobalRef>, text: String) {
    host.post_target(target, move |env, _host, target| api::set_text(env, target, &text));
}

fn post_image_update(host: &HostRuntime, state: &State) {
    let state = state.clone();
    let _ = host.post_ui(move |env, host| {
        apply_image_values(env, host, state.image_view.as_ref(), state.image_fallback.as_ref(), &state.image_bytes,
            &state.image_source, state.icon_size_dp);
        Ok(())
    });
}

fn post_compound_icon(host: &HostRuntime, handle: u64, state: &State, kind: i32) {
    let state = state.clone();
    host.post_view(handle, move |env, host, view| {
        set_compound_icon(env, host, view, &state.icon_bytes, state.icon_size_dp, kind)
    });
}

fn post_spin_text(host: &HostRuntime, field: Option<GlobalRef>, text: String) {
    host.post_target(field, move |env, _host, field| {
        show_spin_values(env, Some(field), &text);
        Ok(())
    });
}

fn post_progress_update(host: &HostRuntime, state: &State) {
    let state = state.clone();
    let _ = host.post_ui(move |env, _host| {
        apply_progress_values_ui(env, &state);
        Ok(())
    });
}

fn native_apply(backend: &mut AndroidBackend, id: EltId, handle: u64, kind: i32, prop: PropKind, value: &PropValue,
) -> bool {
    guard_some!(host = backend.host.clone());
    match (prop, value) {
        (PropKind::Text, PropValue::Text(text)) => {
            guard_some!(state = backend.widget_states.get_mut(&id));
            match kind {
                KIND_BUTTON | KIND_TEXT | KIND_CHECK_BOX | KIND_RADIO_BUTTON | KIND_HYPERLINK => {
                    state.last_text = text.clone();
                    let text = text.clone();
                    host.post_view(handle, move |env, _host, view| {
                        api::set_text(env, view, &text)
                    });
                }
                KIND_TEXT_FIELD | KIND_TEXT_AREA => {
                    state.last_text = text.clone();
                    let state = state.clone();
                    let text = text.clone();
                    host.post_view(handle, move |env, _host, view| {
                        set_edit_text_and_selection(env, view, &text, &state);
                        Ok(())
                    });
                }
                KIND_RICH_TEXT_AREA => {
                    guard_if!(state.rich_loaded && state.last_text == *text, true);
                    state.last_text = text.clone();
                    let first = !state.rich_loaded;
                    state.rich_loaded = true;
                    if first {
                        let mut rich = support::lock_or_recover!(host.ui_state.rich_edits);
                        let entry = rich.entry(handle).or_insert(RichEditState {
                            user_edited: false, initial_reset_pending: false, generation: 0,
                        });
                        entry.initial_reset_pending = true;
                        entry.generation = entry.generation.wrapping_add(1);
                    }
                    let html = text.clone();
                    host.post_view(handle, move |env, host, view| {
                        let applied = {
                            let _guard = SuppressedTextGuard::new(host, handle);
                            (|| -> Result<(), String> {
                                let html_obj: JObject = jstring(env, &html)?.into();
                                let spanned = jcall_static!(env, "android/text/Html",
                                    "fromHtml", "(Ljava/lang/String;I)Landroid/text/Spanned;", &[JValue::Object(&html_obj), JValue::Int(0)])
                                .and_then(ret_object);
                                match spanned {
                                    Ok(spanned) if !spanned.is_null() => {
                                        let rendered = normalize_rich_html(env, host, &spanned).unwrap_or_else(|err| {
                                            support::log_warn(&format!("rich text HTML normalize failed: {err}"));
                                            spanned
                                        });
                                        api::j_void!(env, view, "android/widget/TextView", "setText", "(Ljava/lang/CharSequence;)V",
                                            &[JValue::Object(&rendered)])
                                    }
                                    _ => api::set_text(env, view, &html),
                                }
                            })()
                        };
                        applied?;
                        when!(first, schedule_rich_initial_reset(host, handle););
                        Ok(())
                    });
                }
                KIND_COMBO_BOX => {
                    state.last_text = text.clone();
                    state.combo_desired_text = text.clone();
                    let chosen = state.options.iter().position(|option| option == text).map(|index| index as i32)
                        .unwrap_or(-1);
                    if chosen >= 0 {
                        state.combo_selection = chosen;
                        let spinner = state.combo_spinner.clone();
                        host.post_target(spinner, move |env, _host, spinner| {
                            api::j_void!(env, spinner, "android/widget/AdapterView", "setSelection", "(I)V",
                                &[JValue::Int(chosen)])
                        });
                    }
                }
                KIND_DATE_PICKER => {
                    state.last_text = text.clone();
                    if let Some((year, month, day)) = parse_date_text(text) {
                        state.date_year = year;
                        state.date_month = month;
                        state.date_day = day;
                        let formatted = format_date(year, month, day);
                        post_set_text_target(&host, state.picker_button.clone(), formatted);
                    }
                }
                KIND_TIME_PICKER => {
                    state.last_text = text.clone();
                    if let Some((hour, minute, second)) = parse_time_text(text) {
                        state.time_hour = hour;
                        state.time_minute = minute;
                        state.time_second = second;
                        let formatted = format_time(hour, minute, second);
                        post_set_text_target(&host, state.picker_button.clone(), formatted);
                    }
                }
                KIND_IMAGE => {
                    state.last_text = text.clone();
                    state.image_source = text.clone();
                    state.image_bytes = crate::icon::icon_bytes(text).map(|bytes| bytes.to_vec()).unwrap_or_default();
                    post_image_update(&host, state);
                }
                _ => {}
            }
            true
        }
        (PropKind::Placeholder, PropValue::Text(text))
            if matches!(kind, KIND_TEXT_FIELD | KIND_TEXT_AREA | KIND_RICH_TEXT_AREA) => {
            let text = text.clone();
            host.post_view(handle, move |env, _host, view| {
                let obj: JObject = jstring(env, &text)?.into();
                api::j_void!(env, view, "android/widget/TextView", "setHint", "(Ljava/lang/CharSequence;)V",
                    &[JValue::Object(&obj)])
            });
            true
        }
        (PropKind::Password, PropValue::Bool(password))
            if matches!(kind, KIND_TEXT_FIELD | KIND_TEXT_AREA) => {
            guard_some!(state = backend.widget_states.get_mut(&id));
            state.password = *password;
            let state = state.clone();
            host.post_view(handle, move |env, host, view| {
                apply_password_values(env, host, view, &state, kind);
                Ok(())
            });
            true
        }
        (PropKind::SelRange, PropValue::SelRange(range))
            if matches!(kind, KIND_TEXT_FIELD | KIND_TEXT_AREA) => {
            guard_some!(state = backend.widget_states.get_mut(&id));
            let (mode, start, end) = match range {
                SelRange::None => (0, 0, 0), SelRange::All => (1, 0, 0),
                SelRange::Range(start, end) => (2, (*start).min(i32::MAX as usize) as i32,
                    (*end).min(i32::MAX as usize) as i32),
            };
            state.sel_mode = mode;
            state.sel_start = start.max(0);
            state.sel_end = end.max(0);
            state.sel_set = true;
            let state = state.clone();
            host.post_view(handle, move |env, _host, view| {
                apply_selection_values(env, view, state.sel_mode, state.sel_start, state.sel_end);
                Ok(())
            });
            true
        }
        (PropKind::Checked, PropValue::Bool(checked))
            if matches!(kind, KIND_CHECK_BOX | KIND_RADIO_BUTTON) => {
            if_some!(state = backend.widget_states.get_mut(&id), state.checked = *checked;);
            let checked = *checked;
            host.post_view(handle, move |env, _host, view| {
                api::j_void!(env, view, "android/widget/CompoundButton", "setChecked", "(Z)V",
                    &[JValue::Bool(bool_arg(checked))])
            });
            true
        }
        (PropKind::Options, PropValue::Options(options)) => match kind {
            KIND_COMBO_BOX => {
                guard_some!(state = backend.widget_states.get_mut(&id));
                state.options = options.clone();
                let mut chosen = -1i32;
                if !state.combo_desired_text.is_empty() {
                    if_some!(pos = state.options.iter().position(|option| *option == state.combo_desired_text),
                        chosen = pos as i32;);
                }
                when!(chosen < 0 && !state.options.is_empty(), chosen = 0;);
                state.combo_selection = chosen;
                state.combo_desired_text = if chosen >= 0 { state.options[chosen as usize].clone() } else {
                    String::new()
                };
                let state = state.clone();
                host.post_target(state.combo_spinner.clone(), move |env, _host, spinner| {
                    if_some!(adapter = &state.combo_adapter,
                        populate_combo_values(env, adapter, Some(spinner), &state.options, chosen););
                    Ok(())
                });
                true
            }
            KIND_LIST_BOX => {
                guard_some!(state = backend.widget_states.get_mut(&id));
                state.options = options.clone();
                let state = state.clone();
                host.post_target(state.list_view.clone(), move |env, _host, list| {
                    if_some!(adapter = &state.list_adapter,
                        apply_list_options_values(env, adapter, Some(list), &state.options, &state.list_selection););
                    Ok(())
                });
                true
            }
            _ => false,
        }, (PropKind::Selection, PropValue::Selection(indices)) => match kind {
            KIND_COMBO_BOX => {
                guard_some!(state = backend.widget_states.get_mut(&id));
                if let Some(&index) = indices.first() {
                    let index = index.min(i32::MAX as usize) as i32;
                    if index >= 0 && (index as usize) < state.options.len() {
                        state.combo_selection = index;
                        state.combo_desired_text = state.options[index as usize].clone();
                        let spinner = state.combo_spinner.clone();
                        host.post_target(spinner, move |env, _host, spinner| {
                            api::j_void!(env, spinner, "android/widget/AdapterView", "setSelection", "(I)V",
                                &[JValue::Int(index)])
                        });
                    }
                }
                true
            }
            KIND_LIST_BOX => {
                guard_some!(state = backend.widget_states.get_mut(&id));
                state.list_selection = indices.clone();
                let state = state.clone();
                host.post_target(state.list_view.clone(), move |env, _host, list| {
                    apply_list_selection_values(env, list, state.options.len(), &state.list_selection);
                    Ok(())
                });
                true
            }
            _ => false,
        }, (PropKind::Min | PropKind::Max | PropKind::Value, value)
            if matches!(kind, KIND_SLIDER | KIND_SPIN_BOX | KIND_DOUBLE_SPIN_BOX) => {
            guard_some!(number = support::prop_number(value));
            guard_some!(state = backend.widget_states.get_mut(&id));
            match kind {
                KIND_SLIDER => {
                    let rounded = number.round() as i64;
                    match prop {
                        PropKind::Min => state.slider_min = rounded,
                        PropKind::Max => state.slider_max = rounded.max(state.slider_min),
                        PropKind::Value => state.slider_value = rounded.clamp(state.slider_min, state.slider_max),
                        _ => {}
                    }
                    when!(state.slider_max < state.slider_min, state.slider_max = state.slider_min;);
                    state.slider_value = state.slider_value.clamp(state.slider_min, state.slider_max);
                    let state = state.clone();
                    host.post_target(state.seek_bar.clone(), move |env, _host, seek| {
                        let span = (state.slider_max - state.slider_min).clamp(0, i32::MAX as i64) as i32;
                        let _ = api::j_void!(env, seek, "android/widget/ProgressBar", "setMax", "(I)V", &[JValue::Int(span)]);
                        let progress = (state.slider_value - state.slider_min).clamp(0, span as i64) as i32;
                        let _ = api::j_void!(env, seek, "android/widget/ProgressBar", "setProgress", "(I)V", &[JValue::Int(progress)]);
                        Ok(())
                    });
                }
                KIND_SPIN_BOX => {
                    let rounded = number.round() as i64;
                    match prop {
                        PropKind::Min => state.spin_min = rounded, PropKind::Max => state.spin_max = rounded,
                        PropKind::Value => state.spin_value = rounded, _ => {}
                    }
                    let low = state.spin_min.min(state.spin_max);
                    let high = state.spin_min.max(state.spin_max);
                    state.spin_value = state.spin_value.clamp(low, high);
                    post_spin_text(&host, state.spin_field.clone(), state.spin_value.to_string());
                }
                KIND_DOUBLE_SPIN_BOX => {
                    match prop {
                        PropKind::Min => state.dspin_min = number, PropKind::Max => state.dspin_max = number,
                        PropKind::Value => state.dspin_value = number, _ => {}
                    }
                    let low = state.dspin_min.min(state.dspin_max);
                    let high = state.dspin_min.max(state.dspin_max);
                    when!(state.dspin_value.is_finite(), state.dspin_value = state.dspin_value.clamp(low, high););
                    post_spin_text(&host, state.dspin_field.clone(), format_double(state.dspin_value, state.dspin_decimals));
                }
                _ => {}
            }
            true
        }
        (PropKind::Min | PropKind::Max, value) if kind == KIND_PROGRESS_BAR => {
            guard_some!(number = support::prop_number(value));
            if let Some(state) = backend.widget_states.get_mut(&id) {
                match prop {
                    PropKind::Min => state.progress_min = number.round() as i64,
                    PropKind::Max => state.progress_max = number.round() as i64, _ => {}
                }
                let low = state.progress_min;
                let high = state.progress_max.max(low);
                state.progress_max = high;
                when!(!state.progress_value.is_finite(), state.progress_value = low as f64;);
                state.progress_value = state.progress_value.clamp(low as f64, high as f64);
                post_progress_update(&host, state);
            }
            true
        }
        (PropKind::Progress, value) if kind == KIND_PROGRESS_BAR => {
            guard_some!(number = support::prop_number(value));
            if let Some(state) = backend.widget_states.get_mut(&id) {
                state.progress_value = number;
                let low = state.progress_min;
                let high = state.progress_max.max(low);
                state.progress_max = high;
                when!(state.progress_value.is_finite(),
                    state.progress_value = state.progress_value.clamp(low as f64, high as f64););
                post_progress_update(&host, state);
            }
            true
        }
        (PropKind::TextVisible, PropValue::Bool(visible)) if kind == KIND_PROGRESS_BAR => {
            if_some!(state = backend.widget_states.get_mut(&id), state.progress_text_visible = *visible;);
            let label = backend.widget_states.get(&id).and_then(|state| state.progress_label.clone());
            let visible = *visible;
            host.post_target(label, move |env, _host, label| {
                api::set_visibility(env, label, if visible { api::VIEW_VISIBLE } else { api::VIEW_GONE })
            });
            true
        }
        (PropKind::Decimals, PropValue::Int(decimals)) if kind == KIND_DOUBLE_SPIN_BOX => {
            guard_some!(state = backend.widget_states.get_mut(&id));
            state.dspin_decimals = (*decimals).clamp(0, 20) as i32;
            post_spin_text(&host, state.dspin_field.clone(), format_double(state.dspin_value, state.dspin_decimals));
            true
        }
        (PropKind::Flat, PropValue::Bool(flat)) if kind == KIND_BUTTON => {
            guard_some!(state = backend.widget_states.get_mut(&id));
            state.flat = *flat;
            let default_bg = state.default_background.clone();
            let flat = *flat;
            host.post_view(handle, move |env, host, view| {
                if flat {
                    api::set_background_drawable(env, view, None)?;
                } else if let Some(bg) = default_bg {
                    let resources = get_resources(env, host)?;
                    if_some!(cloned = api::clone_drawable_with_resources(env, bg.as_obj(), &resources)?,
                        api::set_background_drawable(env, view, Some(&cloned))?;);
                }
                Ok(())
            });
            true
        }
        (PropKind::Down, PropValue::Bool(down)) if kind == KIND_BUTTON => {
            let down = *down;
            host.post_view(handle, move |env, _host, view| {
                api::j_void!(env, view, "android/view/View", "setAlpha", "(F)V",
                    &[JValue::Float(if down { 0.65 } else { 1.0 })])?;
                api::j_void!(env, view, "android/view/View", "setPressed", "(Z)V", &[JValue::Bool(bool_arg(down))])
            });
            true
        }
        (PropKind::Default, PropValue::Bool(_)) if kind == KIND_BUTTON => true,
        (PropKind::Href, PropValue::Text(_)) if kind == KIND_HYPERLINK => true,
        (PropKind::Min | PropKind::Max, _) if matches!(kind, KIND_DATE_PICKER | KIND_TIME_PICKER) => true,
        (PropKind::Icon, PropValue::Text(name)) if kind == KIND_IMAGE => {
            let bytes = crate::icon::icon_bytes(name).map(|bytes| bytes.to_vec()).unwrap_or_default();
            guard_some!(state = backend.widget_states.get_mut(&id));
            state.image_bytes = bytes;
            post_image_update(&host, state);
            true
        }
        (PropKind::Icon, PropValue::Text(name))
            if matches!(kind, KIND_BUTTON | KIND_TEXT_FIELD | KIND_CHECK_BOX | KIND_RADIO_BUTTON) => {
            let bytes = crate::icon::icon_bytes(name).map(|bytes| bytes.to_vec()).unwrap_or_default();
            if_some!(state = backend.widget_states.get_mut(&id), state.icon_bytes = bytes;);
            if_some!(state = backend.widget_states.get(&id).cloned(), post_compound_icon(&host, handle, &state, kind););
            true
        }
        (PropKind::LeadingIcon, PropValue::Text(name))
            if matches!(kind, KIND_TEXT_FIELD | KIND_TEXT_AREA) => {
            let bytes = crate::icon::icon_bytes(name).map(|bytes| bytes.to_vec()).unwrap_or_default();
            if_some!(state = backend.widget_states.get_mut(&id), state.icon_bytes = bytes;);
            if_some!(state = backend.widget_states.get(&id).cloned(), post_compound_icon(&host, handle, &state, kind););
            true
        }
        (PropKind::IconSize, PropValue::Int(size))
            if matches!(kind, KIND_IMAGE | KIND_BUTTON | KIND_TEXT_FIELD | KIND_CHECK_BOX | KIND_RADIO_BUTTON) => {
            let size = (*size).clamp(0, i32::MAX as i64) as i32;
            if_some!(state = backend.widget_states.get_mut(&id), state.icon_size_dp = size;);
            if let Some(state) = backend.widget_states.get(&id).cloned() {
                if kind == KIND_IMAGE {
                    post_image_update(&host, &state);
                } else {
                    post_compound_icon(&host, handle, &state, kind);
                }
            }
            true
        }
        (PropKind::FgColor, PropValue::Color(color)) => apply_fg_color(backend, id, handle, kind, *color),
        (PropKind::BgColor, PropValue::Color(color)) => apply_bg_color(backend, id, handle, kind, *color),
        (PropKind::Align, PropValue::Text(align))
            if matches!(kind, KIND_BUTTON | KIND_TEXT | KIND_TEXT_FIELD | KIND_TEXT_AREA
                | KIND_RICH_TEXT_AREA | KIND_CHECK_BOX | KIND_RADIO_BUTTON | KIND_HYPERLINK
                | KIND_DATE_PICKER | KIND_TIME_PICKER | KIND_IMAGE) => {
            apply_align(backend, id, handle, kind, align)
        }
        _ => false,
    }
}

fn apply_progress_values_ui(env: &mut JNIEnv, state: &State) {
    guard_some!(bar = &state.progress_bar);
    let low = state.progress_min;
    let high = state.progress_max.max(low);
    let value = if state.progress_value.is_finite() { state.progress_value.clamp(low as f64, high as f64) } else {
        low as f64
    };
    let range = (high - low).max(1) as f64;
    let fraction = (value - low as f64) / range;
    let progress = (fraction * 1000.0).round() as i32;
    let _ = api::j_void!(env, bar, "android/widget/ProgressBar", "setMax", "(I)V", &[JValue::Int(1000)]);
    let _ = api::j_void!(env, bar, "android/widget/ProgressBar", "setProgress", "(I)V",
        &[JValue::Int(progress.clamp(0, 1000))]);
    if let Some(label) = &state.progress_label {
        let percent = (fraction * 100.0).round() as i64;
        let _ = api::set_text(env, label, &format!("{percent}%"));
    }
}

fn apply_background_choice(env: &mut JNIEnv, host: &HostRuntime, view: &GlobalRef, inherit: bool, rgb: i32,
    default_bg: Option<&GlobalRef>) -> Result<(), String> {
    guard_if!(!inherit, api::set_background_color(env, view, rgb));
    guard_some_ret!(bg = default_bg, api::set_background_drawable(env, view, None));
    let resources = get_resources(env, host)?;
    if_some!(cloned = api::clone_drawable_with_resources(env, bg.as_obj(), &resources)?,
        api::set_background_drawable(env, view, Some(&cloned))?;);
    Ok(())
}

fn color_state_list<'local>(env: &mut JNIEnv<'local>, color: i32) -> Result<JObject<'local>, String> {
    ret_object(jcall_static!(env, "android/content/res/ColorStateList",
        "valueOf", "(I)Landroid/content/res/ColorStateList;", &[JValue::Int(color)])?)
}

fn set_text_color_opt(env: &mut JNIEnv, target: Option<&GlobalRef>, color: i32) -> Result<(), String> {
    if_some!(target = target, api::set_text_color(env, target, color)?;);
    Ok(())
}

fn post_text_color_target(host: &HostRuntime, target: Option<GlobalRef>, color: i32) {
    host.post_target(target, move |env, _host, view| {
        api::set_text_color(env, view, color)?;
        Ok(())
    });
}

fn post_adapter_text_color(host: &HostRuntime, target: Option<GlobalRef>, color: i32) {
    host.post_target(target, move |env, _host, adapter| {
        api::j_void!(env, adapter, "dev/rsfusion/android/host/AndroidHost$ColorArrayAdapter", "setItemTextColor", "(I)V",
            &[JValue::Int(color)])
    });
}

fn post_background_color_target(host: &HostRuntime, target: Option<GlobalRef>, color: i32) {
    host.post_target(target, move |env, _host, view| {
        api::set_background_color(env, view, color)?;
        Ok(())
    });
}

fn post_background_target(host: &HostRuntime, target: Option<GlobalRef>, inherit: bool, rgb: i32,
    default_bg: Option<GlobalRef>) {
    host.post_target(target, move |env, host, view| {
        apply_background_choice(env, host, view, inherit, rgb, default_bg.as_ref())
    });
}

fn apply_fg_color(backend: &mut AndroidBackend, id: EltId, handle: u64, kind: i32, color: Color) -> bool {
    guard_some!(host = backend.host.clone());
    guard_some!(state = backend.widget_states.get(&id).cloned());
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
                (state.spin_field.clone(), state.spin_plus.clone(), state.spin_minus.clone(),
                    state.spin_field_default_text_color, state.spin_button_default_text_color)
            } else {
                (state.dspin_field.clone(), state.dspin_plus.clone(), state.dspin_minus.clone(),
                    state.dspin_field_default_text_color, state.dspin_button_default_text_color)
            };
            let field_color = if inherit { default_field } else { rgb };
            let button_color = if inherit { default_button } else { rgb };
            let _ = host.post_ui(move |env, _host| {
                set_text_color_opt(env, field.as_ref(), field_color)?;
                set_text_color_opt(env, plus.as_ref(), button_color)?;
                set_text_color_opt(env, minus.as_ref(), button_color)?;
                Ok(())
            });
            true
        }
        KIND_COMBO_BOX => {
            let color = if inherit { theme.foreground } else { rgb };
            post_adapter_text_color(&host, state.combo_adapter.clone(), color);
            true
        }
        KIND_LIST_BOX => {
            let color = if inherit { default_color } else { rgb };
            post_adapter_text_color(&host, state.list_adapter.clone(), color);
            true
        }
        KIND_PROGRESS_BAR => {
            let tint = if inherit { theme.accent } else { rgb };
            let label_color = if inherit { default_color } else { rgb };
            let bar = state.progress_bar.clone();
            let label = state.progress_label.clone();
            let _ = host.post_ui(move |env, _host| {
                if let Some(bar) = bar {
                    let csl = color_state_list(env, tint)?;
                    api::j_void!(env, &bar, "android/widget/ProgressBar", "setProgressTintList", "(Landroid/content/res/ColorStateList;)V",
                        &[JValue::Object(&csl)])?;
                }
                set_text_color_opt(env, label.as_ref(), label_color)?;
                Ok(())
            });
            true
        }
        KIND_SLIDER => {
            let tint = if inherit { theme.accent } else { rgb };
            let seek = state.seek_bar.clone();
            host.post_target(seek, move |env, _host, seek| {
                let csl = color_state_list(env, tint)?;
                api::j_void!(env, seek, "android/widget/ProgressBar", "setProgressTintList", "(Landroid/content/res/ColorStateList;)V",
                    &[JValue::Object(&csl)])?;
                api::j_void!(env, seek, "android/widget/AbsSeekBar", "setThumbTintList", "(Landroid/content/res/ColorStateList;)V",
                    &[JValue::Object(&csl)])?;
                Ok(())
            });
            true
        }
        KIND_H_LINE | KIND_V_LINE => {
            let line_color = if inherit { theme.border } else { rgb };
            post_background_color_target(&host, state.line_view.clone(), line_color);
            true
        }
        KIND_IMAGE => {
            let color = if inherit { theme.foreground } else { rgb };
            post_text_color_target(&host, state.image_fallback.clone(), color);
            true
        }
        KIND_DATE_PICKER | KIND_TIME_PICKER => {
            let color = if inherit { state.picker_button_default_text_color } else { rgb };
            post_text_color_target(&host, state.picker_button.clone(), color);
            true
        }
        KIND_BUTTON| KIND_TEXT| KIND_TEXT_FIELD| KIND_TEXT_AREA| KIND_RICH_TEXT_AREA| KIND_CHECK_BOX| KIND_RADIO_BUTTON
        | KIND_HYPERLINK => {
            let color = if inherit { default_color } else { rgb };
            host.post_view(handle, move |env, _host, view| {
                api::set_text_color(env, view, color)?;
                Ok(())
            });
            true
        }
        _ => false,
    }
}

fn apply_bg_color(backend: &mut AndroidBackend, id: EltId, handle: u64, kind: i32, color: Color) -> bool {
    guard_some!(host = backend.host.clone());
    guard_some!(state = backend.widget_states.get(&id).cloned());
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
            post_background_color_target(&host, state.line_view.clone(), color);
            true
        }
        KIND_COMBO_BOX => {
            let fill = if inherit { theme.surface } else { rgb };
            host.post_view(handle, move |env, host, view| {
                let bg = combo_box_background(env, host, fill)?;
                api::j_void!(env, view, "android/view/View", "setBackground", "(Landroid/graphics/drawable/Drawable;)V",
                    &[JValue::Object(&bg)])
            });
            true
        }
        KIND_DATE_PICKER | KIND_TIME_PICKER => {
            post_background_target(&host, state.picker_button.clone(), inherit, rgb,
                state.picker_button_default_bg.clone());
            true
        }
        KIND_SPIN_BOX | KIND_DOUBLE_SPIN_BOX => {
            let (field, field_bg) = if kind == KIND_SPIN_BOX {
                (state.spin_field.clone(), state.spin_field_default_bg.clone())
            } else {
                (state.dspin_field.clone(), state.dspin_field_default_bg.clone())
            };
            let default_bg = state.default_background.clone();
            host.post_view(handle, move |env, host, view| {
                apply_background_choice(env, host, view, inherit, rgb, default_bg.as_ref())?;
                if_some!(field = field.as_ref(),
                    apply_background_choice(env, host, field, inherit, rgb, field_bg.as_ref())?;);
                Ok(())
            });
            true
        }
        _ => {
            let default_bg = state.default_background.clone();
            host.post_view(handle, move |env, host, view| {
                apply_background_choice(env, host, view, inherit, rgb, default_bg.as_ref())
            });
            true
        }
    }
}

fn apply_align(backend: &mut AndroidBackend, id: EltId, handle: u64, kind: i32, align: &str) -> bool {
    guard_some!(host = backend.host.clone());
    guard_some!(state = backend.widget_states.get(&id).cloned());
    let value = align.trim().to_ascii_lowercase();
    let horizontal = if value == "center" || value == "centre" {
        "CENTER_HORIZONTAL"
    } else if value == "right" || value == "end" {
        "END"
    } else {
        "START"
    };
    let is_multiline = matches!(kind, KIND_TEXT_AREA | KIND_RICH_TEXT_AREA);
    if matches!(kind, KIND_BUTTON | KIND_TEXT | KIND_TEXT_FIELD | KIND_TEXT_AREA | KIND_RICH_TEXT_AREA | KIND_CHECK_BOX
            | KIND_RADIO_BUTTON| KIND_HYPERLINK) {
        host.post_view(handle, move |env, _host, view| {
            let h = gravity_name_value(env, horizontal);
            let v = if is_multiline { api::gravity(env, "TOP") } else { api::gravity(env, "CENTER_VERTICAL") };
            api::set_gravity(env, view, "android/widget/TextView", h | v)
        });
    } else if kind == KIND_IMAGE {
        host.post_target(state.image_fallback.clone(), move |env, _host, fallback| {
            let h = gravity_name_value(env, horizontal);
            let top = api::gravity(env, "TOP");
            api::set_gravity(env, fallback, "android/widget/TextView", h | top)
        });
    } else if matches!(kind, KIND_DATE_PICKER | KIND_TIME_PICKER) {
        host.post_target(state.picker_button.clone(), move |env, _host, button| {
            let h = gravity_name_value(env, horizontal);
            let center_v = api::gravity(env, "CENTER_VERTICAL");
            api::set_gravity(env, button, "android/widget/TextView", h | center_v)
        });
    }
    true
}

pub(in crate::ports::android) fn apply(backend: &mut AndroidBackend, id: EltId, handle: u64, kind: i32, prop: PropKind,
    value: &PropValue) -> bool {
    native_apply(backend, id, handle, kind, prop, value)
}

// ---- Core-side native event handling --------------------------------------

fn read_field_text(host: &HostRuntime, field: &GlobalRef) -> Option<String> {
    let field = field.clone();
    host.call_ui(move |env, _host| Ok(api::get_text(env, &field))).ok()
}

fn post_spin_field(host: &HostRuntime, field: Option<GlobalRef>, text: String, finish: Option<u64>) {
    let _ = host.post_ui(move |env, host| {
        show_spin_values(env, field.as_ref(), &text);
        if_some!(handle = finish, bridge::clear_focus_now(env, host, handle););
        Ok(())
    });
}

fn update_spin(backend: &mut AndroidBackend, id: EltId, handle: u64, delta: Option<i32>, finish: bool,
) -> Option<NativeEvent> {
    let host = backend.host.clone()?;
    let is_double = matches!(backend.kinds.get(&id), Some(crate::tree::WidgetKind::DoubleSpinBox));
    let state = backend.widget_states.get(&id)?.clone();
    if is_double {
        let field = state.dspin_field.clone()?;
        let raw = read_field_text(&host, &field);
        let parsed = raw.as_deref().and_then(parse_double_text);
        let base = match (parsed, delta) {
            (Some(value), _) => value,
            (None, Some(_)) => state.dspin_value,
            (None, None) => {
                when!(raw.is_some(), post_spin_field(&host, state.dspin_field.clone(),
                    format_double(state.dspin_value, state.dspin_decimals), None););
                return None;
            }
        };
        let (low, high) = (state.dspin_min.min(state.dspin_max), state.dspin_min.max(state.dspin_max));
        let value = match delta {
            Some(delta) => (base + delta as f64).clamp(low, high), None => base.clamp(low, high),
        };
        let changed = value != state.dspin_value;
        if_some!(state = backend.widget_states.get_mut(&id), state.dspin_value = value;);
        post_spin_field(&host, state.dspin_field.clone(), format_double(value, state.dspin_decimals),
            (delta.is_none() && finish).then_some(handle));
        changed.then_some(NativeEvent::ValueChangedFloat(handle, value))
    } else {
        let field = state.spin_field.clone()?;
        let raw = read_field_text(&host, &field);
        let parsed = raw.as_deref().and_then(parse_int_text);
        let base = match (parsed, delta) {
            (Some(value), _) => value,
            (None, Some(_)) => state.spin_value,
            (None, None) => {
                when!(raw.is_some(), post_spin_field(&host, state.spin_field.clone(), state.spin_value.to_string(), None););
                return None;
            }
        };
        let (low, high) = (state.spin_min.min(state.spin_max), state.spin_min.max(state.spin_max));
        let value = match delta {
            Some(delta) => (base + delta as i64).clamp(low, high), None => base.clamp(low, high),
        };
        let changed = value != state.spin_value;
        if_some!(state = backend.widget_states.get_mut(&id), state.spin_value = value;);
        post_spin_field(&host, state.spin_field.clone(), value.to_string(),
            (delta.is_none() && finish).then_some(handle));
        changed.then_some(NativeEvent::ValueChanged(handle, value))
    }
}

pub(in crate::ports::android) fn handle_spin_nudge(backend: &mut AndroidBackend, id: EltId, handle: u64, delta: i32,
) -> Option<NativeEvent> {
    update_spin(backend, id, handle, Some(delta), false)
}

pub(in crate::ports::android) fn commit_spin_field(backend: &mut AndroidBackend, id: EltId, handle: u64, finish: bool,
) -> Option<NativeEvent> {
    update_spin(backend, id, handle, None, finish)
}

pub(in crate::ports::android) fn open_picker_dialog(backend: &mut AndroidBackend, id: EltId, handle: u64) {
    guard_some!(host = backend.host.clone());
    guard_if!(host.shared.is_quit_requested());
    guard_some!(state = backend.widget_states.get(&id).cloned());
    let kind = match backend.kinds.get(&id).copied() {
        Some(crate::tree::WidgetKind::DatePicker) => KIND_DATE_PICKER,
        Some(crate::tree::WidgetKind::TimePicker) => KIND_TIME_PICKER, _ => return,
    };
    if let Some(old_dialog) = state.picker_dialog.clone() {
        let showing = host.call_ui(move |env, _host| {
                Ok(api::j_bool!(env, &old_dialog, "android/app/Dialog", "isShowing", "()Z", &[]).unwrap_or(false))
            }).unwrap_or(false);
        guard_if!(showing);
    }
    for callback_id in &state.callback_ids {
        host.unregister_callback(*callback_id);
        support::lock_or_recover!(host.ui_state.active_dialogs).remove(callback_id);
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
        guard_if!(host.shared.is_quit_requested());
        guard_if!(!api::activity_alive(env, host));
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
        let current = button.as_ref().map(|b| api::get_text(env, b)).unwrap_or_default();
        if_some!(button = &button, let _ = api::set_text(env, button, &formatted););
        when!(current != formatted, host.shared.push_event(NativeEvent::TextChanged(handle, formatted)););
    });
    let dismiss_callback_id = host.register_callback(move |_env, host, _i, _l, _d, _t| {
        support::lock_or_recover!(host.ui_state.active_dialogs).remove(&set_callback_id);
    });
    if let Some(state) = backend.widget_states.get_mut(&id) {
        state.callback_ids.push(set_callback_id);
        state.callback_ids.push(dismiss_callback_id);
    }
    let created = host.call_ui(move |env, host| -> Result<Option<GlobalRef>, String> {
        guard_if!(host.shared.is_quit_requested() || !api::activity_alive(env, host), Ok(None));
        let listener = if is_date { api::listener_date_set(env, host, set_callback_id)? } else {
            api::listener_time_set(env, host, set_callback_id)?
        };
        let dialog = if is_date {
            let month_zero = date_state.1.saturating_sub(1);
            jnew!(env, "android/app/DatePickerDialog",
                "(Landroid/content/Context;Landroid/app/DatePickerDialog$OnDateSetListener;III)V", &[JValue::Object(host.activity.as_obj()), JValue::Object(&listener), JValue::Int(date_state.0), JValue::Int(month_zero), JValue::Int(date_state.2), ])?
        } else {
            jnew!(env, "android/app/TimePickerDialog",
                "(Landroid/content/Context;Landroid/app/TimePickerDialog$OnTimeSetListener;IIZ)V", &[JValue::Object(host.activity.as_obj()), JValue::Object(&listener), JValue::Int(time_state.0), JValue::Int(time_state.1), JValue::Bool(1), ])?
        };
        let dismiss_listener = api::listener_dialog_dismiss(env, host, dismiss_callback_id)?;
        api::j_void!(env, &dialog, "android/app/Dialog", "setOnDismissListener", "(Landroid/content/DialogInterface$OnDismissListener;)V",
            &[JValue::Object(&dismiss_listener)])?;
        guard_if!(api::j_void!(env, &dialog, "android/app/Dialog", "show", "()V", &[]).is_err(), Ok(None));
        let showing = api::j_bool!(env, &dialog, "android/app/Dialog", "isShowing", "()Z", &[]).unwrap_or(false);
        guard_if!(!showing, Ok(None));
        let global = global_ref(env, &dialog)?;
        support::lock_or_recover!(host.ui_state.active_dialogs).insert(set_callback_id, global.clone());
        Ok(Some(global))
    });
    let failed = match created {
        Ok(Some(dialog)) => {
            if_some!(state = backend.widget_states.get_mut(&id), state.picker_dialog = Some(dialog););
            false
        }
        Ok(None) => true,
        Err(err) => {
            support::log_error(&format!("picker dialog creation failed: {err}"));
            true
        }
    };
    if failed {
        host.unregister_callback(set_callback_id);
        host.unregister_callback(dismiss_callback_id);
        support::lock_or_recover!(host.ui_state.active_dialogs).remove(&set_callback_id);
        if_some!(state = backend.widget_states.get_mut(&id),
            state.callback_ids.retain(|&cb| cb != set_callback_id && cb != dismiss_callback_id););
    }
}

pub(in crate::ports::android) fn destroy(backend: &mut AndroidBackend, id: EltId) {
    guard_some!(host = backend.host.clone());
    guard_some!(state = backend.widget_states.remove(&id));
    if let Some(handle) = backend.id_to_handle.get(&id).copied() {
        bridge::remove_focus_target(&host, handle);
        support::lock_or_recover!(host.ui_state.rich_edits).remove(&handle);
    }
    for callback_id in &state.callback_ids {
        host.unregister_callback(*callback_id);
        support::lock_or_recover!(host.ui_state.active_dialogs).remove(callback_id);
    }
    if let Some(dialog) = state.picker_dialog {
        let _ = host.call_ui(move |env, _host| {
            let _ = api::j_void!(env, &dialog, "android/app/Dialog", "dismiss", "()V", &[]);
            Ok(())
        });
    }
}
