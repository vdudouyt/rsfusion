//! Android platform theme resolution and font helpers implemented in Rust via
//! cached JNI framework calls.

use super::jni_support::*;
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
        let use_size = if size_sp > 0.0 {
            size_sp
        } else {
            self.font_size_sp
        };
        use_size * self.scaled_density
    }
}

fn argb_alpha(color: i32) -> i32 {
    ((color as u32) >> 24) as i32
}

fn argb_red(color: i32) -> i32 {
    (((color as u32) >> 16) & 0xff) as i32
}

fn argb_green(color: i32) -> i32 {
    (((color as u32) >> 8) & 0xff) as i32
}

fn argb_blue(color: i32) -> i32 {
    ((color as u32) & 0xff) as i32
}

fn argb_rgb(r: i32, g: i32, b: i32) -> i32 {
    let clamp = |v: i32| v.max(0).min(255) as u32;
    (0xFF00_0000u32 | (clamp(r) << 16) | (clamp(g) << 8) | clamp(b)) as i32
}

fn flatten(color: i32, background: i32, fallback: i32) -> i32 {
    let alpha = argb_alpha(color);
    if alpha <= 0 {
        return fallback;
    }
    if alpha >= 255 {
        return color;
    }
    let a = alpha as f32 / 255.0;
    let r = (argb_red(color) as f32 * a + argb_red(background) as f32 * (1.0 - a)).round() as i32;
    let g =
        (argb_green(color) as f32 * a + argb_green(background) as f32 * (1.0 - a)).round() as i32;
    let b =
        (argb_blue(color) as f32 * a + argb_blue(background) as f32 * (1.0 - a)).round() as i32;
    argb_rgb(r, g, b)
}

fn blend_argb(background: i32, foreground: i32, t: f32) -> i32 {
    let t = t.max(0.0).min(1.0);
    let r = (argb_red(background) as f32 * (1.0 - t) + argb_red(foreground) as f32 * t).round()
        as i32;
    let g = (argb_green(background) as f32 * (1.0 - t) + argb_green(foreground) as f32 * t)
        .round() as i32;
    let b = (argb_blue(background) as f32 * (1.0 - t) + argb_blue(foreground) as f32 * t).round()
        as i32;
    argb_rgb(r, g, b)
}

fn color_from_argb(color: i32) -> Color {
    Color::Custom(
        argb_red(color).clamp(0, 255) as u8,
        argb_green(color).clamp(0, 255) as u8,
        argb_blue(color).clamp(0, 255) as u8,
    )
}

fn attr_id(env: &mut JNIEnv, name: &'static str) -> Result<i32, String> {
    ret_int(get_static_field(env, "android/R$attr", name, "I")?)
}

fn resolve_color(
    env: &mut JNIEnv,
    activity: &JObject<'_>,
    theme: &JObject<'_>,
    theme_class: &jni::objects::GlobalRef,
    attr_name: &'static str,
    fallback: i32,
) -> Result<i32, String> {
    let attr = attr_id(env, attr_name)?;
    let tv = new_object(env, "android/util/TypedValue", "()V", &[])?;
    let resolved = call_method(
        env,
        theme,
        "android/content/res/Resources$Theme",
        "resolveAttribute",
        "(ILandroid/util/TypedValue;Z)Z",
        &[JValue::Int(attr), JValue::Object(&tv), JValue::Bool(1)],
    )?;
    let resolved = ret_bool(resolved)?;
    if !resolved {
        return Ok(fallback);
    }
    let tv_type = ret_int(get_field(env, &tv, "android/util/TypedValue", "type", "I")?)?;
    let tv_data = ret_int(get_field(env, &tv, "android/util/TypedValue", "data", "I")?)?;
    if (28..=31).contains(&tv_type) {
        return Ok(tv_data);
    }
    let resource_id = ret_int(get_field(env, &tv, "android/util/TypedValue", "resourceId", "I")?)?;
    if resource_id != 0 {
        let resources = ret_object(call_method(
            env,
            activity,
            "android/content/ContextWrapper",
            "getResources",
            "()Landroid/content/res/Resources;",
            &[],
        )?)?;
        if let Ok(list) = call_method(
            env,
            &resources,
            "android/content/res/Resources",
            "getColorStateList",
            "(ILandroid/content/res/Resources$Theme;)Landroid/content/res/ColorStateList;",
            &[JValue::Int(resource_id), JValue::Object(theme)],
        ) {
            if let Ok(list) = ret_object(list) {
                if !list.is_null() {
                    if let Ok(color) = call_method(
                        env,
                        &list,
                        "android/content/res/ColorStateList",
                        "getDefaultColor",
                        "()I",
                        &[],
                    ) {
                        if let Ok(color) = ret_int(color) {
                            let _ = theme_class;
                            return Ok(color);
                        }
                    }
                }
            }
        }
        if let Ok(color) = call_method(
            env,
            activity,
            "android/content/Context",
            "getColor",
            "(I)I",
            &[JValue::Int(resource_id)],
        ) {
            if let Ok(color) = ret_int(color) {
                return Ok(color);
            }
        }
    }
    Ok(fallback)
}

/// Resolve the Activity's platform theme into the portable Theme plus exact
/// density/font-scale values used by Java-side canvas rendering.
pub(super) fn resolve_theme(env: &mut JNIEnv, activity: &JObject<'_>) -> Result<AndroidTheme, String> {
    let resources = ret_object(call_method(
        env,
        activity,
        "android/content/ContextWrapper",
        "getResources",
        "()Landroid/content/res/Resources;",
        &[],
    )?)?;
    let display_metrics = ret_object(call_method(
        env,
        &resources,
        "android/content/res/Resources",
        "getDisplayMetrics",
        "()Landroid/util/DisplayMetrics;",
        &[],
    )?)?;
    let density_value = ret_float(get_field(
        env,
        &display_metrics,
        "android/util/DisplayMetrics",
        "density",
        "F",
    )?)?;
    let density = if density_value > 0.0 { density_value } else { 1.0 };
    let configuration = ret_object(call_method(
        env,
        &resources,
        "android/content/res/Resources",
        "getConfiguration",
        "()Landroid/content/res/Configuration;",
        &[],
    )?)?;
    let font_scale_value = ret_float(get_field(
        env,
        &configuration,
        "android/content/res/Configuration",
        "fontScale",
        "F",
    )?)?;
    let font_scale = if font_scale_value > 0.0 {
        font_scale_value
    } else {
        1.0
    };
    let scaled_density = density * font_scale;
    let ui_mode = ret_int(get_field(
        env,
        &configuration,
        "android/content/res/Configuration",
        "uiMode",
        "I",
    )?)?;
    let dark = (ui_mode & 0x30) == 0x20;

    let theme_obj = ret_object(call_method(
        env,
        activity,
        "android/view/ContextThemeWrapper",
        "getTheme",
        "()Landroid/content/res/Resources$Theme;",
        &[],
    )?)?;
    let theme_class = class_object(env, "android/content/res/Resources$Theme")?;

    let background = resolve_color(
        env,
        activity,
        &theme_obj,
        &theme_class,
        "colorBackground",
        if dark { 0xFF121212u32 as i32 } else { 0xFFFFFFFFu32 as i32 },
    )?;
    let fg_fallback = if dark { 0xFFFFFFFFu32 as i32 } else { 0xFF000000u32 as i32 };
    let fg_raw = resolve_color(
        env,
        activity,
        &theme_obj,
        &theme_class,
        "textColorPrimary",
        fg_fallback,
    )?;
    let foreground = flatten(fg_raw, background, fg_fallback);
    let muted_fallback = if dark { 0xFFB0B0B0u32 as i32 } else { 0xFF555555u32 as i32 };
    let muted_raw = resolve_color(
        env,
        activity,
        &theme_obj,
        &theme_class,
        "textColorSecondary",
        muted_fallback,
    )?;
    let muted_foreground = flatten(muted_raw, background, muted_fallback);
    let accent_fallback = if dark { 0xFF4C8DFFu32 as i32 } else { 0xFF0969DAu32 as i32 };
    let accent_raw = resolve_color(
        env,
        activity,
        &theme_obj,
        &theme_class,
        "colorAccent",
        accent_fallback,
    )?;
    let accent = flatten(accent_raw, background, accent_fallback);
    let surface = resolve_color(
        env,
        activity,
        &theme_obj,
        &theme_class,
        "colorBackgroundFloating",
        background,
    )?;
    let border_fallback = if dark { 0xFF5A5A5Au32 as i32 } else { 0xFFD0D7DEu32 as i32 };
    let border_raw = resolve_color(
        env,
        activity,
        &theme_obj,
        &theme_class,
        "colorControlNormal",
        border_fallback,
    )?;
    let border = flatten(border_raw, background, border_fallback);
    let selection_fallback = blend_argb(background, accent, 0.25);
    let selection_raw = resolve_color(
        env,
        activity,
        &theme_obj,
        &theme_class,
        "colorControlHighlight",
        selection_fallback,
    )?;
    let selection = flatten(selection_raw, background, selection_fallback);
    let link_raw = resolve_color(
        env,
        activity,
        &theme_obj,
        &theme_class,
        "textColorLink",
        accent,
    )?;
    let link = flatten(link_raw, background, accent);
    let error_fallback = if dark { 0xFFF85149u32 as i32 } else { 0xFFCF222Eu32 as i32 };
    let error_raw = resolve_color(
        env,
        activity,
        &theme_obj,
        &theme_class,
        "colorError",
        error_fallback,
    )?;
    let error = flatten(error_raw, background, error_fallback);
    let success = if dark { 0xFF3FB950u32 as i32 } else { 0xFF1A7F37u32 as i32 };

    let mut text_sp = 14.0f32;
    if let Ok(probe) = new_object(
        env,
        "android/widget/TextView",
        "(Landroid/content/Context;)V",
        &[JValue::Object(activity)],
    ) {
        if let Ok(px) = call_method(env, &probe, "android/widget/TextView", "getTextSize", "()F", &[])
            .and_then(ret_float)
        {
            if px > 0.0 && scaled_density > 0.0 {
                let candidate = px / scaled_density;
                if (6.0..=64.0).contains(&candidate) {
                    text_sp = candidate;
                }
            }
        }
    }

    let palette = Palette {
        foreground: color_from_argb(foreground),
        background: color_from_argb(background),
        surface: color_from_argb(surface),
        border: color_from_argb(border),
        muted_foreground: color_from_argb(muted_foreground),
        accent: color_from_argb(accent),
        selection: color_from_argb(selection),
        link: color_from_argb(link),
        error: color_from_argb(error),
        success: color_from_argb(success),
    };
    let theme = Theme {
        palette,
        ui_font: crate::canvas::FontSpec {
            family: "sans-serif".to_string(),
            size: text_sp.round().clamp(1.0, 128.0) as i32,
            bold: false,
            italic: false,
            underline: false,
        },
        monospace_font: crate::canvas::FontSpec {
            family: "monospace".to_string(),
            size: text_sp.round().clamp(1.0, 128.0) as i32,
            bold: false,
            italic: false,
            underline: false,
        },
        dark,
    };
    Ok(AndroidTheme {
        theme,
        dark,
        background,
        foreground,
        surface,
        border,
        muted_foreground,
        accent,
        selection,
        link,
        density,
        scaled_density,
        font_size_sp: text_sp,
    })
}

/// Resolve the platform Typeface for a family/style pair (local reference).
pub(super) fn typeface_for<'local>(
    env: &mut JNIEnv<'local>,
    family: &str,
    bold: bool,
    italic: bool,
) -> Result<JObject<'local>, String> {
    let style = (if bold { 1 } else { 0 }) | (if italic { 2 } else { 0 });
    let name = family.trim();
    if name.is_empty()
        || name.eq_ignore_ascii_case("sans-serif")
        || name.eq_ignore_ascii_case("system")
        || name.eq_ignore_ascii_case("system-ui")
    {
        let default = get_static_field(
            env,
            "android/graphics/Typeface",
            "DEFAULT",
            "Landroid/graphics/Typeface;",
        )?;
        let default_obj = ret_object(default)?;
        return ret_object(call_static_method(
            env,
            "android/graphics/Typeface",
            "create",
            "(Landroid/graphics/Typeface;I)Landroid/graphics/Typeface;",
            &[JValue::Object(&default_obj), JValue::Int(style)],
        )?);
    }
    if name.eq_ignore_ascii_case("monospace") {
        let mono = get_static_field(
            env,
            "android/graphics/Typeface",
            "MONOSPACE",
            "Landroid/graphics/Typeface;",
        )?;
        let mono_obj = ret_object(mono)?;
        return ret_object(call_static_method(
            env,
            "android/graphics/Typeface",
            "create",
            "(Landroid/graphics/Typeface;I)Landroid/graphics/Typeface;",
            &[JValue::Object(&mono_obj), JValue::Int(style)],
        )?);
    }
    let name_value = jstring(env, name)?;
    let name_obj: JObject = name_value.into();
    let result = call_static_method(
        env,
        "android/graphics/Typeface",
        "create",
        "(Ljava/lang/String;I)Landroid/graphics/Typeface;",
        &[JValue::Object(&name_obj), JValue::Int(style)],
    )?;
    let result = ret_object(result)?;
    if result.is_null() {
        let default = get_static_field(
            env,
            "android/graphics/Typeface",
            "DEFAULT",
            "Landroid/graphics/Typeface;",
        )?;
        let default_obj = ret_object(default)?;
        return ret_object(call_static_method(
            env,
            "android/graphics/Typeface",
            "create",
            "(Landroid/graphics/Typeface;I)Landroid/graphics/Typeface;",
            &[JValue::Object(&default_obj), JValue::Int(style)],
        )?);
    }
    Ok(result)
}
