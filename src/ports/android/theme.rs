//! Android platform theme resolution and font helpers implemented in Rust via
//! cached JNI framework calls.

use super::jni_support::*;
use super::android_api as api;
use super::support::{guard_if, when};
use crate::theme::{Palette, Theme};
use crate::types::Color;
use jni::objects::{JObject, JValue};
use jni::JNIEnv;

#[derive(Clone, Debug)]
pub(super) struct AndroidTheme {
    pub theme: Theme,
    pub dark: bool,
    pub background: i32,
    pub foreground: i32,
    pub surface: i32,
    pub border: i32,
    pub muted_foreground: i32,
    pub accent: i32,
    pub selection: i32,
    pub link: i32,
    pub density: f32,
    pub scaled_density: f32,
    pub font_size_sp: f32,
}

impl AndroidTheme {
    pub(super) fn resolved_text_size_px(&self, size_sp: f32) -> f32 {
        let use_size = if size_sp > 0.0 { size_sp } else { self.font_size_sp };
        use_size * self.scaled_density
    }
}

fn flatten(color: i32, background: i32, fallback: i32) -> i32 {
    let alpha = ((color as u32) >> 24) as i32;
    guard_if!(alpha <= 0, fallback);
    guard_if!(alpha >= 255, color);
    let a = alpha as f32 / 255.0;
    let r = (api::color_red(color) as f32 * a + api::color_red(background) as f32 * (1.0 - a)).round() as i32;
    let g = (api::color_green(color) as f32 * a + api::color_green(background) as f32 * (1.0 - a)).round() as i32;
    let b = (api::color_blue(color) as f32 * a + api::color_blue(background) as f32 * (1.0 - a)).round() as i32;
    api::color_from_rgb(r, g, b)
}

fn blend_argb(background: i32, foreground: i32, t: f32) -> i32 {
    let t = t.max(0.0).min(1.0);
    let r = (api::color_red(background) as f32 * (1.0 - t) + api::color_red(foreground) as f32 * t).round() as i32;
    let g = (api::color_green(background) as f32 * (1.0 - t) + api::color_green(foreground) as f32 * t).round() as i32;
    let b = (api::color_blue(background) as f32 * (1.0 - t) + api::color_blue(foreground) as f32 * t).round() as i32;
    api::color_from_rgb(r, g, b)
}

fn color_from_argb(color: i32) -> Color {
    Color::Custom(api::color_red(color).clamp(0, 255) as u8, api::color_green(color).clamp(0, 255) as u8,
        api::color_blue(color).clamp(0, 255) as u8)
}

fn attr_id(env: &mut JNIEnv, name: &'static str) -> Result<i32, String> {
    ret_int(jget_static!(env, "android/R$attr", name, "I")?)
}

fn resolve_color(env: &mut JNIEnv, activity: &JObject<'_>, theme: &JObject<'_>, attr_name: &'static str, fallback: i32,
) -> Result<i32, String> {
    let attr = attr_id(env, attr_name)?;
    let tv = jnew!(env, "android/util/TypedValue", "()V", &[])?;
    let resolved = jcall!(env, theme, "android/content/res/Resources$Theme",
        "resolveAttribute", "(ILandroid/util/TypedValue;Z)Z", &[JValue::Int(attr), JValue::Object(&tv), JValue::Bool(1)])?;
    let resolved = ret_bool(resolved)?;
    guard_if!(!resolved, Ok(fallback));
    let tv_type = ret_int(jget_field!(env, &tv, "android/util/TypedValue", "type", "I")?)?;
    let tv_data = ret_int(jget_field!(env, &tv, "android/util/TypedValue", "data", "I")?)?;
    guard_if!((28..=31).contains(&tv_type), Ok(tv_data));
    let resource_id = ret_int(jget_field!(env, &tv, "android/util/TypedValue", "resourceId", "I")?)?;
    if resource_id != 0 {
        let resources = ret_object(jcall!(env, activity, "android/content/ContextWrapper",
            "getResources", "()Landroid/content/res/Resources;", &[])?)?;
        if let Ok(list) = jcall!(env, &resources, "android/content/res/Resources",
            "getColorStateList", "(ILandroid/content/res/Resources$Theme;)Landroid/content/res/ColorStateList;", &[JValue::Int(resource_id), JValue::Object(theme)]) {
            if let Ok(list) = ret_object(list) {
                if !list.is_null() {
                    if let Ok(color) = jcall!(env, &list, "android/content/res/ColorStateList",
                        "getDefaultColor", "()I", &[]) {
                        guard_if!(let Ok(color) = ret_int(color), Ok(color));
                    }
                }
            }
        }
        if let Ok(color) = jcall!(env, activity, "android/content/Context",
            "getColor", "(I)I", &[JValue::Int(resource_id)]) {
            guard_if!(let Ok(color) = ret_int(color), Ok(color));
        }
    }
    Ok(fallback)
}

/// Resolve the Activity's platform theme into the portable Theme plus exact
/// density/font-scale values used by Java-side canvas rendering.
pub(super) fn resolve_theme(env: &mut JNIEnv, activity: &JObject<'_>) -> Result<AndroidTheme, String> {
    let resources = ret_object(jcall!(env, activity, "android/content/ContextWrapper",
        "getResources", "()Landroid/content/res/Resources;", &[])?)?;
    let display_metrics = ret_object(jcall!(env, &resources, "android/content/res/Resources",
        "getDisplayMetrics", "()Landroid/util/DisplayMetrics;", &[])?)?;
    let density_value = ret_float(jget_field!(env, &display_metrics, "android/util/DisplayMetrics", "density", "F")?)?;
    let density = if density_value > 0.0 { density_value } else { 1.0 };
    let configuration = ret_object(jcall!(env, &resources, "android/content/res/Resources",
        "getConfiguration", "()Landroid/content/res/Configuration;", &[])?)?;
    let font_scale_value = ret_float(jget_field!(env, &configuration,
        "android/content/res/Configuration", "fontScale", "F")?)?;
    let font_scale = if font_scale_value > 0.0 { font_scale_value } else { 1.0 };
    let scaled_density = density * font_scale;
    let ui_mode = ret_int(jget_field!(env, &configuration, "android/content/res/Configuration", "uiMode", "I")?)?;
    let dark = (ui_mode & 0x30) == 0x20;

    let theme_obj = ret_object(jcall!(env, activity, "android/view/ContextThemeWrapper",
        "getTheme", "()Landroid/content/res/Resources$Theme;", &[])?)?;
    let resolve = |env: &mut JNIEnv, name: &'static str, fallback: i32| {
        resolve_color(env, activity, &theme_obj, name, fallback)
    };
    let background_fallback = if dark { 0xFF121212u32 as i32 } else { 0xFFFFFFFFu32 as i32 };
    let background = resolve(env, "colorBackground", background_fallback)?;
    let fg_fallback = if dark { 0xFFFFFFFFu32 as i32 } else { 0xFF000000u32 as i32 };
    let foreground = flatten(resolve(env, "textColorPrimary", fg_fallback)?, background, fg_fallback);
    let muted_fallback = if dark { 0xFFB0B0B0u32 as i32 } else { 0xFF555555u32 as i32 };
    let muted_foreground = flatten(resolve(env, "textColorSecondary", muted_fallback)?, background, muted_fallback);
    let accent_fallback = if dark { 0xFF4C8DFFu32 as i32 } else { 0xFF0969DAu32 as i32 };
    let accent = flatten(resolve(env, "colorAccent", accent_fallback)?, background, accent_fallback);
    let surface = resolve(env, "colorBackgroundFloating", background)?;
    let border_fallback = if dark { 0xFF5A5A5Au32 as i32 } else { 0xFFD0D7DEu32 as i32 };
    let border = flatten(resolve(env, "colorControlNormal", border_fallback)?, background, border_fallback);
    let selection_fallback = blend_argb(background, accent, 0.25);
    let selection = flatten(resolve(env, "colorControlHighlight", selection_fallback)?, background, selection_fallback);
    let link = flatten(resolve(env, "textColorLink", accent)?, background, accent);
    let error_fallback = if dark { 0xFFF85149u32 as i32 } else { 0xFFCF222Eu32 as i32 };
    let error = flatten(resolve(env, "colorError", error_fallback)?, background, error_fallback);
    let success = if dark { 0xFF3FB950u32 as i32 } else { 0xFF1A7F37u32 as i32 };

    let mut text_sp = 14.0f32;
    if let Ok(probe) = jnew!(env, "android/widget/TextView",
        "(Landroid/content/Context;)V", &[JValue::Object(activity)]) {
        if let Ok(px) = jcall!(env, &probe, "android/widget/TextView", "getTextSize", "()F", &[]).and_then(ret_float)
        {
            if px > 0.0 && scaled_density > 0.0 {
                let candidate = px / scaled_density;
                when!((6.0..=64.0).contains(&candidate), text_sp = candidate;);
            }
        }
    }

    let palette = Palette {
        foreground: color_from_argb(foreground), background: color_from_argb(background),
        surface: color_from_argb(surface), border: color_from_argb(border),
        muted_foreground: color_from_argb(muted_foreground), accent: color_from_argb(accent),
        selection: color_from_argb(selection), link: color_from_argb(link), error: color_from_argb(error),
        success: color_from_argb(success),
    };
    let theme = Theme {
        palette, ui_font: crate::canvas::FontSpec {
            family: "sans-serif".to_string(), size: text_sp.round().clamp(1.0, 128.0) as i32, bold: false,
            italic: false, underline: false,
        }, monospace_font: crate::canvas::FontSpec {
            family: "monospace".to_string(), size: text_sp.round().clamp(1.0, 128.0) as i32, bold: false, italic: false,
            underline: false,
        }, dark,
    };
    Ok(AndroidTheme {
        theme, dark, background, foreground, surface, border, muted_foreground, accent, selection, link, density,
        scaled_density, font_size_sp: text_sp,
    })
}

fn typeface_style<'local>(env: &mut JNIEnv<'local>, base: JObject<'local>, style: i32,
) -> Result<JObject<'local>, String> {
    ret_object(jcall_static!(env, "android/graphics/Typeface",
        "create", "(Landroid/graphics/Typeface;I)Landroid/graphics/Typeface;", &[JValue::Object(&base), JValue::Int(style)])?)
}

/// Resolve the platform Typeface for a family/style pair (local reference).
pub(super) fn typeface_for<'local>(env: &mut JNIEnv<'local>, family: &str, bold: bool, italic: bool,
) -> Result<JObject<'local>, String> {
    let style = (if bold { 1 } else { 0 }) | (if italic { 2 } else { 0 });
    let name = family.trim();
    let base = if name.is_empty() || name.eq_ignore_ascii_case("sans-serif") || name.eq_ignore_ascii_case("system")
        || name.eq_ignore_ascii_case("system-ui")
    {
        Some("DEFAULT")
    } else if name.eq_ignore_ascii_case("monospace") {
        Some("MONOSPACE")
    } else {
        None
    };
    if let Some(field) = base {
        let base_obj = ret_object(jget_static!(env, "android/graphics/Typeface", field, "Landroid/graphics/Typeface;")?)?;
        return typeface_style(env, base_obj, style);
    }
    let name_obj: JObject = jstring(env, name)?.into();
    let result = ret_object(jcall_static!(env, "android/graphics/Typeface",
        "create", "(Ljava/lang/String;I)Landroid/graphics/Typeface;", &[JValue::Object(&name_obj), JValue::Int(style)])?)?;
    guard_if!(!result.is_null(), Ok(result));
    let default_obj = ret_object(jget_static!(env, "android/graphics/Typeface", "DEFAULT", "Landroid/graphics/Typeface;")?)?;
    typeface_style(env, default_obj, style)
}
